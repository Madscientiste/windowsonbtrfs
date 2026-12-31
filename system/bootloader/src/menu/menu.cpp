/* Copyright (c) Mark Harmstone 2020
 *
 * This file is part of Quibble.
 *
 * Quibble is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Lesser General Public Licence as published by
 * the Free Software Foundation, either version 3 of the Licence, or
 * (at your option) any later version.
 *
 * Quibble is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Lesser General Public Licence for more details.
 *
 * You should have received a copy of the GNU Lesser General Public Licence
 * along with Quibble.  If not, see <http://www.gnu.org/licenses/>. */

#include <string.h>
#include "config.h"
#include "quibble.h"
#include "misc.h"
#include "x86.h"
#include "print.h"
#include "quibbleproto.h"
#include "btrfs/owner.h"
#include "signatures/sigload.h"
#include "start/bootlog.h"
#include "start/once.h"
#include "start/spare.h"

typedef struct {
    LIST_ENTRY list_entry;
    LIST_ENTRY children;
    char name[1];
} ini_section;

typedef struct {
    LIST_ENTRY list_entry;
    char* name;
    char* value;
} ini_value;

#define VERSION "Quibble " PROJECT_VER

#define URL "https://github.com/maharmstone/quibble"

static boot_option* options = NULL;
static unsigned int num_options, selected_option;

extern void* framebuffer;
extern EFI_GRAPHICS_OUTPUT_MODE_INFORMATION gop_info;
extern unsigned int font_height;
extern text_pos console_pos;

static const char timeout_message[] = "Time until selected option is chosen: ";
static const wchar_t timeout_messagew[] = L"Time until selected option is chosen: ";

static char* copy_string(const char* s, size_t len) {
    char* out;

    if (EFI_ERROR(systable->BootServices->AllocatePool(EfiLoaderData, len + 1, (void**)&out)))
        return nullptr;

    memcpy(out, s, len);
    out[len] = 0;

    return out;
}

static EFI_STATUS parse_ini_file(char* data, LIST_ENTRY* ini_sections) {
    EFI_STATUS Status;
    char* s = data;
    char* sectname = NULL;
    unsigned int sectnamelen = 0;
    ini_section* sect = NULL;

    do {
        if (*s == '[') {
            sectname = s + 1;
            sectnamelen = 0;
            sect = NULL;

            s++;
            do {
                s++;
                sectnamelen++;
            } while (*s != 0 && *s != ']' && *s != '\n');

            while (*s != 0 && *s != '\n') {
                s++;
            }
        } else if (*s == '\n')
            s++;
        else if (*s == ';') { // comment
            while (*s != 0 && *s != '\n') {
                s++;
            }
        } else {
            char* line = s;
            unsigned int linelen = 0;
            char* name = line;
            unsigned int namelen;
            char* value = NULL;
            unsigned int valuelen = 0;
            ini_value* item;

            do {
                linelen++;
                s++;
            } while (*s != 0 && *s != '\n');

            namelen = linelen;

            for (unsigned int i = 0; i < linelen; i++) {
                if (line[i] == '=') {
                    namelen = i;
                    value = &line[i+1];
                    valuelen = linelen - i - 1;
                    break;
                }
            }

            // remove whitespace round name
            while (namelen > 0 && (*name == ' ' || *name == '\t' || *name == '\r')) {
                name++;
                namelen--;
            }

            while (namelen > 0 && (name[namelen - 1] == ' ' || name[namelen - 1] == '\t' || name[namelen - 1] == '\r')) {
                namelen--;
            }

            if (namelen == 0)
                continue;

            // remove whitespace round value
            while (valuelen > 0 && (*value == ' ' || *value == '\t' || *value == '\r')) {
                value++;
                valuelen--;
            }

            while (valuelen > 0 && (value[valuelen - 1] == ' ' || value[valuelen - 1] == '\t' || value[valuelen - 1] == '\r')) {
                valuelen--;
            }

            // remove quotes around value
            if (valuelen >= 2 && *value == '"' && value[valuelen - 1] == '"') {
                value++;
                valuelen -= 2;
            }

            if (!sect) { // allocate new section
                Status = systable->BootServices->AllocatePool(EfiLoaderData, offsetof(ini_section, name[0]) + sectnamelen + 1,
                                                              (void**)&sect);
                if (EFI_ERROR(Status)) {
                    print_error("AllocatePool", Status);
                    return Status;
                }

                InitializeListHead(&sect->children);
                memcpy(sect->name, sectname, sectnamelen);
                sect->name[sectnamelen] = 0;

                InsertTailList(ini_sections, &sect->list_entry);
            }

            Status = systable->BootServices->AllocatePool(EfiLoaderData, sizeof(ini_value) + namelen + 1 + valuelen + 1,
                                                          (void**)&item);
            if (EFI_ERROR(Status)) {
                print_error("AllocatePool", Status);
                return Status;
            }

            item->name = (char*)item + sizeof(ini_value);
            item->value = item->name + namelen + 1;

            memcpy(item->name, name, namelen);
            item->name[namelen] = 0;

            memcpy(item->value, value, valuelen);
            item->value[valuelen] = 0;

            InsertTailList(&sect->children, &item->list_entry);
        }
    } while (*s != 0);

    return EFI_SUCCESS;
}

static EFI_STATUS populate_options_from_ini(LIST_ENTRY* ini_sections, unsigned int* timeout) {
    EFI_STATUS Status;
    LIST_ENTRY* le;
    ini_section* os_sect = NULL;
    ini_section* freeldr_sect = NULL;
    boot_option* opt;
    ini_value* default_val = NULL;
    unsigned int num = 0;

    le = ini_sections->Flink;
    while (le != ini_sections) {
        ini_section* sect = _CR(le, ini_section, list_entry);

        if (!stricmp(sect->name, "Operating Systems"))
            os_sect = sect;
        else if (!stricmp(sect->name, "FREELOADER"))
            freeldr_sect = sect;

        le = le->Flink;
    }

    if (!os_sect)
        return EFI_SUCCESS;

    num_options = 0;

    le = os_sect->children.Flink;
    while (le != &os_sect->children) {
        ini_value* v = _CR(le, ini_value, list_entry);

        if (v->value[0] != 0)
            num_options++;

        le = le->Flink;
    }

    if (num_options == 0)
        return EFI_SUCCESS;

    selected_option = 0;

    Status = systable->BootServices->AllocatePool(EfiLoaderData, sizeof(boot_option) * num_options, (void**)&options);
    if (EFI_ERROR(Status)) {
        print_error("AllocatePool", Status);
        return Status;
    }

    memset(options, 0, sizeof(boot_option) * num_options);

    opt = options;

    if (freeldr_sect) {
        le = freeldr_sect->children.Flink;
        while (le != &freeldr_sect->children) {
            ini_value* v = _CR(le, ini_value, list_entry);

            if (!stricmp(v->name, "DefaultOS"))
                default_val = v;
            else if (!stricmp(v->name, "TimeOut")) {
                bool numeric = true;
                char* s = v->value;

                while (*s != 0) {
                    if (*s < '0' || *s > '9') {
                        numeric = false;
                        break;
                    }

                    s++;
                }

                if (numeric) {
                    s = v->value;

                    *timeout = 0;

                    while (*s != 0) {
                        *timeout *= 10;
                        *timeout += *s - '0';

                        s++;
                    }
                }
            }

            le = le->Flink;
        }
    }

    num = 0;

    le = os_sect->children.Flink;
    while (le != &os_sect->children) {
        ini_value* v = _CR(le, ini_value, list_entry);

        if (v->value[0] != 0) {
            unsigned int len = strlen(v->value);
            LIST_ENTRY* le2;
            ini_section* sect = NULL;
            unsigned int wlen;

            if (gop_console) {
                size_t len = strlen(v->value);

                Status = systable->BootServices->AllocatePool(EfiLoaderData, len + 1, (void**)&opt->name);
                if (EFI_ERROR(Status)) {
                    print_error("AllocatePool", Status);
                    return Status;
                }

                memcpy(opt->name, v->value, len + 1);
            } else {
                Status = utf8_to_utf16(NULL, 0, &wlen, v->value, len);
                if (EFI_ERROR(Status)) {
                    print_error("utf8_to_utf16", Status);
                    return Status;
                }

                Status = systable->BootServices->AllocatePool(EfiLoaderData, wlen + sizeof(wchar_t), (void**)&opt->namew);
                if (EFI_ERROR(Status)) {
                    print_error("AllocatePool", Status);
                    return Status;
                }

                Status = utf8_to_utf16(opt->namew, wlen, &wlen, v->value, len);
                if (EFI_ERROR(Status)) {
                    print_error("utf8_to_utf16", Status);
                    return Status;
                }

                opt->namew[wlen / sizeof(wchar_t)] = 0;
            }

            // find matching section
            le2 = ini_sections->Flink;
            while (le2 != ini_sections) {
                ini_section* sect2 = _CR(le2, ini_section, list_entry);

                if (!stricmp(sect2->name, v->name)) {
                    sect = sect2;
                    break;
                }

                le2 = le2->Flink;
            }

            if (sect) {
                le2 = sect->children.Flink;

                while (le2 != &sect->children) {
                    ini_value* v2 = _CR(le2, ini_value, list_entry);

                    if (v2->value[0] != 0) {
                        if (!stricmp(v2->name, "SystemPath")) {
                            unsigned int len = strlen(v2->value);

                            Status = systable->BootServices->AllocatePool(EfiLoaderData, len + 1, (void**)&opt->system_path);
                            if (EFI_ERROR(Status)) {
                                print_error("AllocatePool", Status);
                                return Status;
                            }

                            memcpy(opt->system_path, v2->value, len + 1);
                        } else if (!stricmp(v2->name, "Options")) {
                            unsigned int len = strlen(v2->value);

                            Status = systable->BootServices->AllocatePool(EfiLoaderData, len + 1, (void**)&opt->options);
                            if (EFI_ERROR(Status)) {
                                print_error("AllocatePool", Status);
                                return Status;
                            }

                            memcpy(opt->options, v2->value, len + 1);
                        } else if (!stricmp(v2->name, "Detail"))
                            opt->detail = copy_string(v2->value, strlen(v2->value));
                        else if (!stricmp(v2->name, "Snapshot"))
                            opt->snapshot = v2->value[0] == '1';
                    }

                    le2 = le2->Flink;
                }
            }

            if (default_val && !stricmp(v->name, default_val->value))
                selected_option = num;

            opt++;
            num++;
        }

        le = le->Flink;
    }

    return EFI_SUCCESS;
}

static EFI_STATUS load_ini_file(unsigned int* timeout) {
    EFI_STATUS Status;
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_GUID guid = EFI_LOADED_IMAGE_PROTOCOL_GUID;
    EFI_GUID guid2 = SIMPLE_FILE_SYSTEM_PROTOCOL;
    EFI_LOADED_IMAGE_PROTOCOL* image;
    EFI_FILE_IO_INTERFACE* fs;
    EFI_FILE_HANDLE dir;
    char* data = NULL;
    size_t size;
    LIST_ENTRY ini_sections;

    InitializeListHead(&ini_sections);

    Status = bs->OpenProtocol(image_handle, &guid, (void**)&image, image_handle, NULL,
                              EFI_OPEN_PROTOCOL_BY_HANDLE_PROTOCOL);
    if (EFI_ERROR(Status)) {
        print_error("OpenProtocol", Status);
        return Status;
    }

    if (!image->DeviceHandle)
        goto end2;

    Status = bs->OpenProtocol(image->DeviceHandle, &guid2, (void**)&fs, image_handle, NULL,
                              EFI_OPEN_PROTOCOL_BY_HANDLE_PROTOCOL);
    if (EFI_ERROR(Status)) {
        print_error("OpenProtocol", Status);
        goto end2;
    }

    Status = open_parent_dir(fs, image->FilePath, &dir);
    if (EFI_ERROR(Status)) {
        print_error("open_parent_dir", Status);
        goto end;
    }

    Status = read_file(bs, dir, L"freeldr.ini", (void**)&data, &size);

    dir->Close(dir);

    if (EFI_ERROR(Status)) {
        print_string("Error opening freeldr.ini.\n");
        print_error("read_file", Status);
        goto end;
    }

    Status = parse_ini_file(data, &ini_sections);
    if (EFI_ERROR(Status)) {
        print_error("parse_ini_file", Status);
        goto end;
    }

    Status = populate_options_from_ini(&ini_sections, timeout);
    if (EFI_ERROR(Status)) {
        print_error("populate_options_from_ini", Status);
        goto end;
    }

    Status = EFI_SUCCESS;

end:
    while (!IsListEmpty(&ini_sections)) {
        ini_section* sect = _CR(ini_sections.Flink, ini_section, list_entry);

        RemoveEntryList(&sect->list_entry);

        while (!IsListEmpty(&sect->children)) {
            ini_value* v = _CR(sect->children.Flink, ini_value, list_entry);

            RemoveEntryList(&v->list_entry);

            bs->FreePool(v);
        }

        bs->FreePool(sect);
    }

    if (data)
        bs->FreePages((EFI_PHYSICAL_ADDRESS)(uintptr_t)data, page_count(size));

    bs->CloseProtocol(image->DeviceHandle, &guid2, image_handle, NULL);

end2:
    bs->CloseProtocol(image_handle, &guid, image_handle, NULL);

    return Status;
}

// Days since 1970, and back.
static int64_t days_from_date(int y, unsigned int m, unsigned int d) {
    y -= m <= 2;

    int era = y / 400;
    unsigned int yoe = y - (era * 400), doy = (((153 * (m > 2 ? m - 3 : m + 9)) + 2) / 5) + d - 1;

    return (era * 146097LL) + (yoe * 365) + (yoe / 4) - (yoe / 100) + doy - 719468;
}

static void date_from_days(int64_t days, int* y, unsigned int* m, unsigned int* d) {
    days += 719468;

    int64_t era = days / 146097;
    unsigned int doe = days - (era * 146097), yoe = (doe - (doe / 1460) + (doe / 36524) - (doe / 146096)) / 365;
    unsigned int doy = doe - ((365 * yoe) + (yoe / 4) - (yoe / 100)), mp = ((5 * doy) + 2) / 153;

    *d = doy - (((153 * mp) + 2) / 5) + 1;
    *m = mp < 10 ? mp + 3 : mp - 9;
    *y = yoe + (era * 400) + (*m <= 2);
}

static const char* const months[] = { "January", "February", "March", "April", "May", "June", "July", "August",
                                      "September", "October", "November", "December" };
static const char* const weekdays[] = { "Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday" };

// Our snapshots are named "2026-12-27 18.30 Before the update", in local time. Others get their creation date.
static void name_snapshot(boot_option* opt, const EFI_SUBVOL_INFO* info, int64_t today, uint64_t* sort) {
    static const char pattern[] = "0000-00-00 00.00", previous[] = "Previous Windows";
    const char* n = info->name;
    unsigned int v[5] = {}, field = 0;
    char s[80], *p = s;
    bool ours = true;
    int64_t days;
    int year;
    unsigned int month, day;

    // The top of the disk has no name and no date. It only gets here once a snapshot has replaced that Windows.
    if (!n[0]) {
        *sort = UINT64_MAX;
        opt->name = copy_string(previous, sizeof(previous) - 1);
        return;
    }

    for (unsigned int i = 0; i < sizeof(pattern) - 1 && ours; i++) {
        if (pattern[i] == '0') {
            ours = n[i] >= '0' && n[i] <= '9';
            v[field] = (v[field] * 10) + n[i] - '0';
        } else {
            ours = n[i] == pattern[i];
            field++;
        }
    }

    if (ours && v[1] >= 1 && v[1] <= 12 && (n[16] == 0 || n[16] == ' ')) {
        days = days_from_date(v[0], v[1], v[2]);
        opt->detail = n[16] == ' ' ? copy_string(&n[17], strlen(&n[17])) : nullptr;
    } else {
        days = info->created / 86400;
        v[3] = info->created / 3600 % 24;
        v[4] = info->created / 60 % 60;
        opt->detail = copy_string(n, strlen(n));
    }

    date_from_days(days, &year, &month, &day);
    *sort = (((days * 24) + v[3]) * 60) + v[4];

    if (days == today)
        p = stpcpy(p, "Today");
    else if (days == today - 1)
        p = stpcpy(p, "Yesterday");
    else if (days < today && days > today - 7)
        p = stpcpy(p, weekdays[days % 7]);
    else {
        p = dec_to_str(p, day);
        p = stpcpy(p, " ");
        p = stpcpy(p, months[month - 1]);

        int this_year;

        date_from_days(today, &this_year, &month, &day);

        if (year != this_year) {
            p = stpcpy(p, " ");
            p = dec_to_str(p, year);
        }
    }

    p = stpcpy(p, v[3] < 10 ? ", 0" : ", ");
    p = dec_to_str(p, v[3]);
    p = stpcpy(p, v[4] < 10 ? ":0" : ":");
    p = dec_to_str(p, v[4]);

    opt->name = copy_string(s, p - s);

    if (!gop_console && !EFI_ERROR(systable->BootServices->AllocatePool(EfiLoaderData, (p - s + 3) * sizeof(wchar_t), (void**)&opt->namew))) {
        wchar_t* w = opt->namew;

        *w++ = ' ';
        *w++ = ' ';

        for (char* c = s; c < p; c++) {
            *w++ = *c;
        }

        *w = 0;
    }
}

// A damaged disk can hide who made it. The snapshot may be a good one, so the menu shows it with this warning.
static char* warn_about_owner(const char* detail) {
    static const char warning[] = "Unknown owner. ";
    char s[sizeof(warning) + sizeof(EFI_SUBVOL_INFO::name)], *p;

    p = stpcpy(s, warning);

    if (detail)
        p = stpcpy(p, detail);

    return copy_string(s, p - s);
}

// Fills out with the snapshots of one Windows that can start, newest first. Returns how many.
static unsigned int find_snapshots(const boot_option* opt, boot_option* out, unsigned int max) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_GUID list_guid = EFI_LIST_SUBVOLS_GUID, open_guid = EFI_OPEN_SUBVOL_GUID;
    EFI_LIST_SUBVOLS_PROTOCOL* list;
    EFI_OPEN_SUBVOL_PROTOCOL* open;
    EFI_FILE_IO_INTERFACE* fs;
    EFI_HANDLE handle = nullptr;
    EFI_SUBVOL_INFO* infos;
    EFI_TIME now;
    char *arc_name, *path;
    wchar_t kernel[MAX_PATH];
    unsigned int num = 0, len;
    UINTN count = 0;
    int64_t today = 0;

    static uint64_t sort[256];

    if (!opt->system_path || strnicmp(opt->system_path, "btrfs(", 6))
        return 0;

    if (EFI_ERROR(parse_arc_name(bs, opt->system_path, &fs, &arc_name, &path, &handle)))
        return 0;

    if (EFI_ERROR(bs->HandleProtocol(handle, &list_guid, (void**)&list)) || EFI_ERROR(bs->HandleProtocol(handle, &open_guid, (void**)&open)))
        return 0;

    if (list->ListSubvols(list, &count, nullptr) != EFI_BUFFER_TOO_SMALL)
        return 0;

    if (EFI_ERROR(bs->AllocatePool(EfiLoaderData, count * sizeof(EFI_SUBVOL_INFO), (void**)&infos)))
        return 0;

    for (UINTN i = 0; i < count; i++)
        infos[i].owner = SUBVOL_OWNER_UNKNOWN; // an older btrfs.efi doesn't fill this in

    if (EFI_ERROR(list->ListSubvols(list, &count, infos)))
        return 0;

    if (!EFI_ERROR(systable->RuntimeServices->GetTime(&now, nullptr)))
        today = days_from_date(now.Year, now.Month, now.Day);

    static const wchar_t file[] = L"\\System32\\ntoskrnl.exe";

    if (EFI_ERROR(utf8_to_utf16(kernel, sizeof(kernel) - sizeof(file), &len, path, strlen(path))))
        return 0;

    memcpy(&kernel[len / sizeof(wchar_t)], file, sizeof(file));

    for (UINTN i = 0; i < count && num < max && num < 256; i++) {
        EFI_FILE_HANDLE top, h;
        boot_option snap = {};
        uint64_t when;
        unsigned int at;
        char s[40], *p;

        // Read-only ones are fine: the Windows driver runs a copy of them.
        if (infos[i].is_default || infos[i].owner == SUBVOL_OF_A_USER)
            continue;

        if (EFI_ERROR(open->OpenSubvol(open, infos[i].id, &top)))
            continue;

        bool windows = !EFI_ERROR(open_file(top, &h, kernel));

        if (windows)
            h->Close(h);

        top->Close(top);

        if (!windows)
            continue;

        name_snapshot(&snap, &infos[i], today, &when);

        if (infos[i].owner == SUBVOL_OWNER_UNKNOWN)
            snap.detail = warn_about_owner(snap.detail);
        else
            snap.subvol = infos[i].id;

        snap.snapshot = true;
        snap.system_path = opt->system_path;

        p = stpcpy(s, "/SUBVOL=");
        p = hex_to_str(p, infos[i].id);
        len = opt->options ? strlen(opt->options) : 0;

        if (EFI_ERROR(bs->AllocatePool(EfiLoaderData, len + (p - s) + 1, (void**)&snap.options)))
            break;

        memcpy(snap.options, opt->options, len);
        memcpy(&snap.options[len], s, p - s + 1);

        // The list is in order of creation, so a copy from the same minute goes above its original.
        for (at = num; at > 0 && sort[at - 1] <= when; at--) {
            sort[at] = sort[at - 1];
            out[at] = out[at - 1];
        }

        sort[at] = when;
        out[at] = snap;
        num++;
    }

    bs->FreePool(infos);

    return num;
}

static void add_snapshots() {
    static constexpr unsigned int MAX = 100;
    boot_option* all;
    unsigned int num = 0, new_selected = 0;

    if (EFI_ERROR(systable->BootServices->AllocatePool(EfiLoaderData, sizeof(boot_option) * num_options * (MAX + 1), (void**)&all)))
        return;

    for (unsigned int i = 0; i < num_options; i++) {
        if (i == selected_option)
            new_selected = num;

        all[num++] = options[i];

        // The backup entry of a Windows has the same snapshots, so list them once.
        bool listed = false;
        for (unsigned int j = 0; j < i; j++) {
            if (options[i].system_path && options[j].system_path && !strcmp(options[i].system_path, options[j].system_path))
                listed = true;
        }

        if (!listed)
            num += find_snapshots(&options[i], &all[num], MAX);
    }

    options = all;
    num_options = num;
    selected_option = new_selected;
}

static char spare_name[] = "Windows, with the older boot loader";

// Only after a start that failed. The default choice stays as it is.
static void add_spare() {
    static char detail[] = "For when the new boot loader stops before Windows";
    static wchar_t name[] = L"Windows, with the older boot loader";
    boot_option* all;

    if (!bootlog_blames_loader() || !spare_exists() ||
        EFI_ERROR(systable->BootServices->AllocatePool(EfiLoaderData, sizeof(boot_option) * (num_options + 1), (void**)&all)))
        return;
    memcpy(all, options, sizeof(boot_option) * num_options);
    all[num_options++] = { spare_name, name, nullptr, nullptr, detail, false };
    options = all;
}

static EFI_STATUS draw_box(EFI_SIMPLE_TEXT_OUT_PROTOCOL* con, unsigned int x, unsigned int y,
                           unsigned int w, unsigned int h) {
    EFI_STATUS Status;
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    INT32 col, row;
    wchar_t* s;

    Status = bs->AllocatePool(EfiLoaderData, (w + 1) * sizeof(wchar_t), (void**)&s);
    if (EFI_ERROR(Status)) {
        print_error("AllocatePool", Status);
        return Status;
    }

    col = con->Mode->CursorColumn;
    row = con->Mode->CursorRow;

    for (unsigned int i = y; i < y + h; i++) {
        Status = con->SetCursorPosition(con, x, i);
        if (EFI_ERROR(Status)) {
            print_error("SetCursorPosition", Status);
            bs->FreePool(s);
            return Status;
        }

        if (i == y) {
            s[0] = BOXDRAW_DOWN_RIGHT;

            for (unsigned int j = 1; j <= w - 2; j++) {
                s[j] = BOXDRAW_HORIZONTAL;
            }

            s[w - 1] = BOXDRAW_DOWN_LEFT;
        } else if (i == y + h - 1) {
            s[0] = BOXDRAW_UP_RIGHT;

            for (unsigned int j = 1; j <= w - 2; j++) {
                s[j] = BOXDRAW_HORIZONTAL;
            }

            s[w - 1] = BOXDRAW_UP_LEFT;
        } else {
            s[0] = BOXDRAW_VERTICAL;

            for (unsigned int j = 1; j <= w - 2; j++) {
                s[j] = ' ';
            }

            s[w - 1] = BOXDRAW_VERTICAL;
        }

        s[w] = 0;

        Status = con->OutputString(con, (CHAR16*)s);
        if (EFI_ERROR(Status)) {
            con->SetCursorPosition(con, col, row);
            print_error("OutputString", Status);
            bs->FreePool(s);
            return Status;
        }
    }

    con->SetCursorPosition(con, col, row);

    bs->FreePool(s);

    return EFI_SUCCESS;
}

static EFI_STATUS draw_option(EFI_SIMPLE_TEXT_OUT_PROTOCOL* con, unsigned int pos, unsigned int width,
                              wchar_t* text, bool selected) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_STATUS Status;
    wchar_t* s;
    unsigned int len;

    Status = con->SetCursorPosition(con, 1, pos + 3);
    if (EFI_ERROR(Status)) {
        print_error("SetCursorPosition", Status);
        return Status;
    }

    if (selected) {
        Status = con->SetAttribute(con, EFI_BLACK | EFI_BACKGROUND_LIGHTGRAY);
        if (EFI_ERROR(Status)) {
            print_error("SetAttribute", Status);
            return Status;
        }
    }

    Status = bs->AllocatePool(EfiLoaderData, (width + 1) * sizeof(wchar_t), (void**)&s);
    if (EFI_ERROR(Status)) {
        print_error("AllocatePool", Status);
        return Status;
    }

    len = wcslen(text);

    for (unsigned int i = 0; i < width; i++) {
        s[i] = ' ';
    }

    s[width] = 0;

    memcpy(s, text, (len < width ? len : width) * sizeof(wchar_t));

    // FIXME - add ellipsis if truncated?

    Status = con->OutputString(con, (CHAR16*)s);
    if (EFI_ERROR(Status)) {
        print_error("OutputString", Status);
        bs->FreePool(s);
        return Status;
    }

    if (selected) { // change back
        Status = con->SetAttribute(con, EFI_LIGHTGRAY | EFI_BACKGROUND_BLACK);
        if (EFI_ERROR(Status)) {
            print_error("SetAttribute", Status);
            bs->FreePool(s);
            return Status;
        }
    }

    bs->FreePool(s);

    return EFI_SUCCESS;
}

static EFI_STATUS draw_options(EFI_SIMPLE_TEXT_OUT_PROTOCOL* con, unsigned int cols) {
    EFI_STATUS Status;

    // FIXME - paging

    for (unsigned int i = 0; i < num_options; i++) {
        Status = draw_option(con, i, cols - 3, options[i].namew, i == selected_option);
        if (EFI_ERROR(Status)) {
            print_error("draw_option", Status);
            return Status;
        }
    }

    return EFI_SUCCESS;
}

static EFI_STATUS print_spaces(EFI_SIMPLE_TEXT_OUT_PROTOCOL* con, unsigned int num) {
    EFI_STATUS Status;

    for (unsigned int i = 0; i < num; i++) {
        Status = con->OutputString(con, (CHAR16*)L" ");
        if (EFI_ERROR(Status)) {
            print_error("OutputString", Status);
            return Status;
        }
    }

    return EFI_SUCCESS;
}

static void print(const wchar_t* s) {
    systable->ConOut->OutputString(systable->ConOut, (CHAR16*)s);
}

static void print_dec(uint32_t v) {
    wchar_t s[12], *p;

    if (v == 0) {
        print(L"0");
        return;
    }

    s[11] = 0;
    p = &s[11];

    while (v != 0) {
        p = &p[-1];

        *p = (v % 10) + '0';

        v /= 10;
    }

    print(p);
}

static void draw_box_gop(unsigned int x, unsigned int y, unsigned int w, unsigned int h) {
    uint32_t* base;

    memset((uint32_t*)framebuffer + (y * gop_info.PixelsPerScanLine) + x, 0xff, w * sizeof(uint32_t));
    memset((uint32_t*)framebuffer + ((y + h) * gop_info.PixelsPerScanLine) + x, 0xff, w * sizeof(uint32_t));

    base = (uint32_t*)framebuffer + ((y + 1) * gop_info.PixelsPerScanLine);
    for (unsigned int i = 0; i < h - 1; i++) {
        base[x] = base[x + w - 1] = 0xffffffff;
        base += gop_info.PixelsPerScanLine;
    }
}

static void draw_rect(unsigned int x, unsigned int y, unsigned int w, unsigned int h, uint32_t colour) {
    uint32_t* base;

    base = (uint32_t*)framebuffer + (y * gop_info.PixelsPerScanLine) + x;

    for (unsigned int i = 0; i < h; i++) {
        for (unsigned int j = 0; j < w; j++) {
            base[j] = colour;
        }

        base += gop_info.PixelsPerScanLine;
    }
}

static void draw_option_gop(unsigned int num, const char* name, bool selected) {
    text_pos p;

    // FIXME - non-TTF

    draw_rect(font_height + 1, (font_height * (num + 3)) + 1 + (font_height / 4),
              gop_info.HorizontalResolution - (2 * font_height) - 2, font_height,
              selected ? 0xcccccc : 0x000000);

    p.x = font_height * 3 / 2;
    p.y = font_height * (num + 4);

    if (selected)
        draw_text_ft(name, p, 0xcccccc, 0x000000);
    else
        draw_text_ft(name, p, 0x000000, 0xffffff);
}

static void draw_options_gop() {
    // FIXME - paging

    for (unsigned int i = 0; i < num_options; i++) {
        draw_option_gop(i, options[i].name, i == selected_option);
    }
}

static EFI_STATUS clear_screen() {
    EFI_SIMPLE_TEXT_OUT_PROTOCOL* con = systable->ConOut;

    if (gop_console) {
        memset(framebuffer, 0, gop_info.PixelsPerScanLine * gop_info.VerticalResolution * 4);
        memset(shadow_fb, 0, gop_info.PixelsPerScanLine * gop_info.VerticalResolution * 4);

        console_pos.x = 0;
        console_pos.y = font_height;
        return EFI_SUCCESS;
    }

    EFI_STATUS Status = con->ClearScreen(con);
    if (EFI_ERROR(Status)) {
        print_error("ClearScreen", Status);
        return Status;
    }

    Status = con->SetCursorPosition(con, 0, 0);
    if (EFI_ERROR(Status))
        print_error("SetCursorPosition", Status);

    return Status;
}

// WoB Manager asked for one start of a snapshot. Then nobody has to choose.
static bool start_once() {
    unsigned int asked = once_find(options, num_options);

    if (asked == num_options || EFI_ERROR(clear_screen()) || !once_announce(&options[asked]))
        return false;

    selected_option = asked;
    bootlog_fact("chosen in", "WoB Manager");
    return true;
}

EFI_STATUS show_menu(EFI_SYSTEM_TABLE* systable, boot_option** ret) {
    EFI_STATUS Status;
    UINTN cols, rows;
    EFI_EVENT evt;
    EFI_SIMPLE_TEXT_OUT_PROTOCOL* con = systable->ConOut;
    bool cursor_visible = con->Mode->CursorVisible;
    unsigned int timer = 10;
    bool timer_cancelled = false;

    static const uint64_t one_second = 10000000;

    // prevent the firmware from thinking we're hanging
    Status = systable->BootServices->SetWatchdogTimer(0, 0, 0, NULL);
    if (EFI_ERROR(Status)) {
        print_error("SetWatchdogTimer", Status);
        return Status;
    }

    if (gop_console) {
        text_pos p;

        memset(framebuffer, 0, gop_info.PixelsPerScanLine * gop_info.VerticalResolution * 4); // clear screen

        p.x = 0;
        p.y = font_height;

        draw_text_ft(VERSION "\n", p, 0x000000, 0xffffff);
        draw_text_ft(URL "\n", p, 0x000000, 0xffffff);
    } else {
        Status = con->ClearScreen(con);
        if (EFI_ERROR(Status)) {
            print_error("ClearScreen", Status);
            return Status;
        }

        Status = con->SetCursorPosition(con, 0, 0);
        if (EFI_ERROR(Status)) {
            print_error("SetCursorPosition", Status);
            return Status;
        }

        Status = con->QueryMode(con, con->Mode->Mode, &cols, &rows);
        if (EFI_ERROR(Status)) {
            print_error("QueryMode", Status);
            return Status;
        }

        std::string_view trouble = bootlog_trouble();

        // There are two lines above the box.
        if (trouble.size() > (cols * 2) - 1)
            trouble.remove_suffix(trouble.size() - (cols * 2) + 1);
        print_string(trouble.empty() ? VERSION "\n" URL : trouble);
        print_string("\n");
    }

    // FIXME - BCD support

    Status = load_ini_file(&timer);
    if (EFI_ERROR(Status)) {
        print_error("load_ini_file", Status);
        return Status;
    }

    if (num_options == 0) {
        print_string("No options found in INI file.\n");
        bootlog_end("stopped: freeldr.ini has no menu entries");
        return EFI_ABORTED;
    }

    if (timer > 0) {
        add_snapshots();
        bootlog_name_snapshot(options, num_options);
        add_spare();
        sig_serial("LOADER-LOG ");
        sig_serial(bootlog_trouble());
        sig_serial("\r\n");
        if (start_once())
            timer = 0;
        else
            bootlog_step("waiting for a choice");
    }

    if (timer > 0 && gop_console) {
        Status = run_picker(options, num_options, &selected_option, timer);
        if (EFI_ERROR(Status))
            return Status;
    } else if (timer > 0) {
        unsigned int timer_pos;

        if (gop_console) {
            text_pos p;
            char s[10];

            draw_box_gop(font_height, font_height * 3, gop_info.HorizontalResolution - (font_height * 2), gop_info.VerticalResolution - (font_height * 5));

            draw_options_gop();

            p.x = font_height;
            p.y = gop_info.VerticalResolution - (font_height * 3 / 4);

            draw_text_ft(timeout_message, p, 0x000000, 0xffffff);

            timer_pos = p.x;

            dec_to_str(s, timer);
            draw_text_ft(s, p, 0x000000, 0xffffff);
        } else {
            if (cursor_visible)
                con->EnableCursor(con, false);

            Status = draw_box(con, 0, 2, cols - 1, rows - 3);
            if (EFI_ERROR(Status)) {
                print_error("draw_box", Status);
                goto end;
            }

            Status = draw_options(con, cols);
            if (EFI_ERROR(Status)) {
                print_error("draw_options", Status);
                goto end;
            }

            Status = con->SetCursorPosition(con, 0, rows - 1);
            if (EFI_ERROR(Status)) {
                print_error("SetCursorPosition", Status);
                return Status;
            }

            print(timeout_messagew);
            print_dec(timer);
        }

        /* The second parameter to CreateEvent was originally TPL_APPLICATION, but some old
         * EFIs ignore the specs and return EFI_INVALID_PARAMETER if you do this. */
        Status = systable->BootServices->CreateEvent(EVT_TIMER, TPL_CALLBACK, NULL, NULL, &evt);
        if (EFI_ERROR(Status)) {
            print_error("CreateEvent", Status);
            goto end;
        }

        Status = systable->BootServices->SetTimer(evt, TimerPeriodic, one_second);
        if (EFI_ERROR(Status)) {
            print_error("SetTimer", Status);
            goto end;
        }

        do {
            UINTN index;
            EFI_EVENT events[2];
            EFI_INPUT_KEY key;

            events[0] = evt;
            events[1] = systable->ConIn->WaitForKey;

            Status = systable->BootServices->WaitForEvent(2, events, &index);
            if (EFI_ERROR(Status)) {
                print_error("WaitForEvent", Status);
                goto end;
            }

            if (index == 0) { // timer
                timer--;

                if (gop_console) {
                    text_pos p;
                    char s[10];

                    p.x = timer_pos;
                    p.y = gop_info.VerticalResolution - (font_height * 3 / 4);

                    draw_rect(p.x, p.y - font_height, font_height * 5,
                              gop_info.VerticalResolution - p.y + font_height, 0x000000);

                    dec_to_str(s, timer);
                    draw_text_ft(s, p, 0x000000, 0xffffff);
                } else {
                    Status = con->SetCursorPosition(con, (sizeof(timeout_messagew) - sizeof(wchar_t)) / sizeof(wchar_t), rows - 1);
                    if (EFI_ERROR(Status)) {
                        print_error("SetCursorPosition", Status);
                        return Status;
                    }

                    Status = print_spaces(con, cols - (sizeof(timeout_messagew) - sizeof(wchar_t)) / sizeof(wchar_t) - 1);
                    if (EFI_ERROR(Status)) {
                        print_error("print_spaces", Status);
                        return Status;
                    }

                    Status = con->SetCursorPosition(con, (sizeof(timeout_messagew) - sizeof(wchar_t)) / sizeof(wchar_t), rows - 1);
                    if (EFI_ERROR(Status)) {
                        print_error("SetCursorPosition", Status);
                        return Status;
                    }

                    print_dec(timer);
                }

                if (timer == 0) {
                    Status = systable->BootServices->SetTimer(evt, TimerCancel, 0);
                    if (EFI_ERROR(Status)) {
                        print_error("SetTimer", Status);
                        goto end;
                    }

                    break;
                }
            } else { // key press
                unsigned int old_option = selected_option;

                if (!timer_cancelled) {
                    Status = systable->BootServices->SetTimer(evt, TimerCancel, 0);
                    if (EFI_ERROR(Status)) {
                        print_error("SetTimer", Status);
                        goto end;
                    }

                    timer_cancelled = true;

                    if (gop_console) {
                        unsigned int y = gop_info.VerticalResolution - (font_height * 7 / 4);

                        draw_rect(font_height, y, timer_pos + (font_height * 5),
                                  gop_info.VerticalResolution - y, 0x000000);
                    } else {
                        Status = con->SetCursorPosition(con, 0, rows - 1);
                        if (EFI_ERROR(Status)) {
                            print_error("SetCursorPosition", Status);
                            return Status;
                        }

                        Status = print_spaces(con, cols - 1);
                        if (EFI_ERROR(Status)) {
                            print_error("print_spaces", Status);
                            return Status;
                        }
                    }
                }

                Status = systable->ConIn->ReadKeyStroke(systable->ConIn, &key);
                if (EFI_ERROR(Status)) {
                    print_error("ReadKeyStroke", Status);
                    goto end;
                }

                if (key.UnicodeChar == 0xd || // enter
                    key.ScanCode == 3) { // right
                    break;
                }

                if (key.ScanCode == 2) { // down
                    selected_option++;

                    if (selected_option == num_options)
                        selected_option = 0;
                } else if (key.ScanCode == 1) { // up
                    if (selected_option == 0)
                        selected_option = num_options - 1;
                    else
                        selected_option--;
                } else if (key.ScanCode == 0x17) // escape
                    return EFI_ABORTED;

                if (key.ScanCode == 1 || key.ScanCode == 2) {
                    if (gop_console) {
                        draw_option_gop(old_option, options[old_option].name, false);
                        draw_option_gop(selected_option, options[selected_option].name, true);
                    } else {
                        Status = draw_options(con, cols);
                        if (EFI_ERROR(Status)) {
                            print_error("draw_options", Status);
                            goto end;
                        }
                    }
                }
            }
        } while (true);
    }

    *ret = &options[selected_option];

    Status = clear_screen();
    if (EFI_ERROR(Status))
        goto end;

    if ((*ret)->name == spare_name) {
        if (prepare_spare())
            choose_spare();
        Status = EFI_ABORTED;
    } else
        Status = EFI_SUCCESS;

end:
    if (cursor_visible && !gop_console)
        con->EnableCursor(con, true);

    return Status;
}
