// Runs the boot loader's btrfs reader on Linux, on a disk image that is damaged in memory.
// Usage: test IMAGE COMMAND [ARG]...     (test.sh explains the commands)
#include "misc.h"
#include <efilink.h>
#include "quibbleproto.h"
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "btrfs.h"
#include "owner.h"

int mkdir(const char* path, unsigned int mode); // sys/stat.h and btrfs.h use the same names
EFI_STATUS EFIAPI efi_main(EFI_HANDLE image, EFI_SYSTEM_TABLE* table);
uint32_t calc_crc32c(uint32_t seed, const uint8_t* msg, unsigned int len);

typedef struct {
    uint64_t offset; // on the disk
    uint64_t address;
    int copy;
    bool used;
} block_place;

static uint8_t *disk, *original;
static size_t disk_size;
static uint32_t node_size;
static block_place* places;
static size_t place_count;
static uint64_t bad_from, bad_to; // reads that touch this range fail
static bool fail_first_copies;
static bool verbose;

static EFI_DRIVER_BINDING_PROTOCOL* driver;
static EFI_SIMPLE_FILE_SYSTEM_PROTOCOL* fs;
static EFI_LIST_SUBVOLS_PROTOCOL* subvols;

static bool same_guid(const EFI_GUID* a, EFI_GUID b) { return !memcmp(a, &b, sizeof(b)); }

static EFI_STATUS EFIAPI allocate_pool(EFI_MEMORY_TYPE type, UINTN size, void** out) {
    (void)type;
    if (size > 0x40000000)
        return EFI_OUT_OF_RESOURCES;
    *out = malloc(size);
    memset(*out, 0xa5, size); // code that uses memory it never wrote gets caught
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI free_pool(void* p) { free(p); return EFI_SUCCESS; }

static EFI_STATUS EFIAPI read_blocks(EFI_BLOCK_IO_PROTOCOL* self, UINT32 id, EFI_LBA lba, UINTN size, void* buf) {
    uint64_t from = lba * self->Media->BlockSize;
    (void)id;
    if (lba > self->Media->LastBlock || size > disk_size - from || size % self->Media->BlockSize)
        return EFI_INVALID_PARAMETER;
    if (from < bad_to && from + size > bad_from)
        return EFI_DEVICE_ERROR;
    for (size_t i = 0; i < place_count; i++) {
        if (from < places[i].offset + node_size && from + size > places[i].offset) {
            places[i].used = true;
            if (fail_first_copies && places[i].copy == 0)
                return EFI_DEVICE_ERROR;
        }
    }
    memcpy(buf, disk + from, size);
    return EFI_SUCCESS;
}

static EFI_BLOCK_IO_MEDIA media = { .BlockSize = 512, .MediaPresent = TRUE };
static EFI_BLOCK_IO_PROTOCOL block_io = { .Media = &media, .ReadBlocks = read_blocks };

static EFI_STATUS EFIAPI open_protocol(EFI_HANDLE handle, EFI_GUID* guid, void** out, EFI_HANDLE agent,
                                       EFI_HANDLE controller, UINT32 attributes) {
    EFI_GUID block_guid = EFI_BLOCK_IO_PROTOCOL_GUID;
    (void)handle; (void)agent; (void)controller; (void)attributes;
    if (out)
        *out = same_guid(guid, block_guid) ? (void*)&block_io : (void*)&media;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI close_protocol(EFI_HANDLE a, EFI_GUID* b, EFI_HANDLE c, EFI_HANDLE d) {
    (void)a; (void)b; (void)c; (void)d;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI locate_handles(EFI_LOCATE_SEARCH_TYPE type, EFI_GUID* guid, void* key, UINTN* count,
                                        EFI_HANDLE** out) {
    (void)type; (void)guid; (void)key; (void)count; (void)out;
    return EFI_NOT_FOUND;
}

static EFI_STATUS EFIAPI install(EFI_HANDLE* handle, EFI_GUID* guid, EFI_INTERFACE_TYPE type, void* interface) {
    EFI_GUID binding = EFI_DRIVER_BINDING_PROTOCOL_GUID;
    (void)handle; (void)type;
    if (same_guid(guid, binding))
        driver = interface;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI install_many(EFI_HANDLE* handle, ...) {
    EFI_GUID fs_guid = EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID, subvols_guid = EFI_LIST_SUBVOLS_GUID;
    __builtin_ms_va_list args;
    EFI_GUID* guid;
    __builtin_ms_va_start(args, handle);
    while ((guid = __builtin_va_arg(args, EFI_GUID*))) {
        void* interface = __builtin_va_arg(args, void*);
        if (same_guid(guid, fs_guid))
            fs = interface;
        else if (same_guid(guid, subvols_guid))
            subvols = interface;
    }
    __builtin_ms_va_end(args);
    return EFI_SUCCESS;
}

static EFI_BOOT_SERVICES boot_services;
static EFI_SYSTEM_TABLE system_table = { .BootServices = &boot_services };

static uint64_t hash(uint64_t h, const void* data, size_t len) {
    for (const uint8_t* p = data; len > 0; p++, len--)
        h = (h ^ *p) * 0x100000001b3;
    return h;
}

static void utf8(const CHAR16* in, char* out) {
    for (; *in; in++) {
        if (*in < 0x80)
            *out++ = (char)*in;
        else if (*in < 0x800) {
            *out++ = (char)(0xc0 | *in >> 6);
            *out++ = (char)(0x80 | (*in & 0x3f));
        } else {
            *out++ = (char)(0xe0 | *in >> 12);
            *out++ = (char)(0x80 | (*in >> 6 & 0x3f));
            *out++ = (char)(0x80 | (*in & 0x3f));
        }
    }
    *out = 0;
}

typedef struct {
    uint64_t hash;
    int files, errors;
} walk_result;

// The loader reads boot files in pieces, so the pieces here have an odd size too.
static EFI_STATUS read_all(EFI_FILE_PROTOCOL* f, uint64_t* h, size_t* total, FILE* out) {
    static uint8_t buf[100001];
    *total = 0;
    for (;;) {
        UINTN len = *total % 3 == 1 ? 512 : sizeof(buf);
        EFI_STATUS Status = f->Read(f, &len, buf);
        if (EFI_ERROR(Status))
            return Status;
        if (len == 0)
            return EFI_SUCCESS;
        *h = hash(*h, buf, len);
        *total += len;
        if (out)
            fwrite(buf, 1, len, out);
        if (*total > 0x4000000) // a damaged size
            return EFI_ABORTED;
    }
}

static void walk(EFI_FILE_PROTOCOL* dir, const char* out, walk_result* r, int depth) {
    static union { EFI_FILE_INFO info; uint8_t room[2048]; } entry;
    for (int entries = 0; entries < 20000 && r->files < 20000; entries++) {
        UINTN len = sizeof(entry) - sizeof(CHAR16); // a file that is called a folder has no end of name
        EFI_FILE_PROTOCOL* f;
        char name[4096], path[40000]; // made-up names can be long
        bool is_dir;
        EFI_STATUS Status = dir->Read(dir, &len, &entry);
        if (EFI_ERROR(Status)) {
            r->errors++;
            return;
        }
        if (len == 0)
            return;
        is_dir = entry.info.Attribute & EFI_FILE_DIRECTORY;
        utf8(entry.info.FileName, name);
        snprintf(path, sizeof(path), "%s/%s", out ? out : "", name);
        r->hash = hash(r->hash, name, strlen(name));
        r->files++;
        Status = dir->Open(dir, &f, entry.info.FileName, EFI_FILE_MODE_READ, 0);
        if (EFI_ERROR(Status)) {
            r->errors++;
            continue;
        }
        if (is_dir) {
            if (out)
                mkdir(path, 0700);
            if (depth < 8)
                walk(f, out ? path : NULL, r, depth + 1);
        } else {
            size_t total;
            uint64_t h = r->hash;
            FILE* file = out ? fopen(path, "wb") : NULL;
            Status = read_all(f, &h, &total, file);
            if (file)
                fclose(file);
            if (EFI_ERROR(Status)) {
                r->errors++;
                if (verbose)
                    printf("error: %s\n", path);
            } else
                r->hash = h;
        }
        f->Close(f);
    }
}

// Starts the reader from nothing and reads the whole disk. No answer means that the disk is refused.
static bool read_disk(const char* out, walk_result* r) {
    static int handle;
    EFI_FILE_PROTOCOL* root;
    EFI_SUBVOL_INFO* list;
    UINTN count = 16;
    memset(r, 0, sizeof(*r));
    r->hash = 0xcbf29ce484222325;
    fs = NULL;
    if (EFI_ERROR(efi_main(&handle, &system_table)) || EFI_ERROR(driver->Start(driver, &handle, NULL)) || !fs)
        return false;
    if (EFI_ERROR(fs->OpenVolume(fs, &root)))
        return false;
    list = malloc(count * sizeof(*list));
    subvols->ListSubvols(subvols, &count, list);
    free(list);
    walk(root, out, r, 0);
    root->Close(root);
    return true;
}

static superblock* super(void) { return (superblock*)(disk + superblock_addrs[0]); }

static void fix_csum(uint8_t* block, uint32_t size) {
    uint32_t csum = ~calc_crc32c(0xffffffff, block + 32, size - 32);
    memcpy(block, &csum, 4);
}

// A tree block carries its own address, so both copies can be found without the reader's help.
static void find_places(void) {
    node_size = super()->leaf_size;
    places = calloc(disk_size / 4096, sizeof(*places));
    for (uint64_t offset = 0x11000; offset + node_size <= disk_size; offset += 4096) {
        tree_header* t = (tree_header*)(disk + offset);
        uint32_t csum = ~calc_crc32c(0xffffffff, disk + offset + 32, node_size - 32);
        int copy = 0;
        if (memcmp(&t->fs_uuid, &super()->uuid, 16) || memcmp(t->csum, &csum, 4))
            continue;
        for (size_t i = 0; i < place_count; i++)
            copy += places[i].address == t->address;
        places[place_count++] = (block_place){ .offset = offset, .address = t->address, .copy = copy };
    }
}

static void die(const char* why) { printf("FAIL: %s\n", why); exit(1); }

// Every system on the disk belongs to one person, so the menu may leave out none of them.
static void owners(void) {
    EFI_SUBVOL_INFO list[16];
    UINTN count = 16;
    if (EFI_ERROR(subvols->ListSubvols(subvols, &count, list)) || count != 2)
        die("the list does not have the normal Windows and its snapshot");
    for (UINTN i = 0; i < count; i++) {
        if (list[i].owner != SUBVOL_OURS)
            die("the menu would hide or doubt a good system");
    }
    printf("the normal Windows and its snapshot both count as ours\n");
}

static walk_result good;

static void must_match(const char* what) {
    walk_result r;
    if (!read_disk(NULL, &r))
        die(what);
    if (r.errors || r.hash != good.hash)
        die(what);
    printf("%s: all %d names and files are right\n", what, r.files);
}

static void restore(void) { memcpy(disk, original, disk_size); bad_from = bad_to = 0; fail_first_copies = false; }

// The damage of one copy of every tree block.
enum { FLIP, LOST_SECTOR, OLD_GENERATION, WRONG_PLACE };
static void damage_copy(int copy, int how) {
    for (size_t i = 0; i < place_count; i++) {
        tree_header* t = (tree_header*)(disk + places[i].offset);
        if (places[i].copy != copy)
            continue;
        if (how == FLIP) {
            ((uint8_t*)t)[200] ^= 1;
            continue;
        }
        if (how == LOST_SECTOR) {
            for (int k = 0; k < 4096; k++)
                ((uint8_t*)t)[k] ^= 0xff;
            continue;
        }
        if (how == OLD_GENERATION)
            t->generation--;
        else
            t->address += node_size;
        fix_csum((uint8_t*)t, node_size);
    }
}

static void metadata(void) {
    size_t used = 0;
    for (size_t i = 0; i < place_count; i++)
        used += places[i].used;
    printf("%zu tree blocks on the disk, %zu read\n", place_count, used);
    damage_copy(0, FLIP);
    must_match("one wrong bit in every first copy");
    restore();
    damage_copy(1, FLIP);
    must_match("one wrong bit in every second copy");
    restore();
    damage_copy(0, LOST_SECTOR);
    must_match("4 KB of noise in every first copy");
    restore();
    fail_first_copies = true;
    must_match("no first copy can be read");
    restore();
    damage_copy(0, OLD_GENERATION);
    must_match("every first copy missed its last write");
    restore();
    damage_copy(0, WRONG_PLACE);
    must_match("every first copy belongs to another place");
    restore();
}

// With both copies damaged, the reader may only say that it can't read.
static void both(void) {
    int tried = 0, refused = 0;
    for (size_t i = 0; i < place_count; i++) {
        walk_result r;
        if (!places[i].used || places[i].copy != 0)
            continue;
        for (size_t j = 0; j < place_count; j++) {
            if (places[j].address == places[i].address)
                disk[places[j].offset + 150] ^= 4;
        }
        tried++;
        if (!read_disk(NULL, &r))
            refused++;
        else if (!r.errors)
            die("both copies of a block were damaged, and nothing was said");
        for (size_t j = 0; j < place_count; j++) {
            if (places[j].address == places[i].address)
                disk[places[j].offset + 150] ^= 4;
        }
    }
    if (!tried)
        die("no block was damaged");
    printf("both copies damaged, %d blocks in turn: %d disks refused, the others gave an error\n", tried, refused);
}

// Damages the data of the file that holds MARK. EXPECT is "error", or "right" when there is a second copy.
static void data(const char* mark, const char* expect) {
    int found = 0;
    for (size_t i = 0; i + strlen(mark) < disk_size; i += 4096) {
        if (!memcmp(disk + i, mark, strlen(mark))) {
            walk_result r;
            disk[i + 100] ^= 1;
            found++;
            if (!read_disk(NULL, &r))
                die("the disk was refused");
            if (!strcmp(expect, "error") ? r.errors != 1 : (r.errors || r.hash != good.hash))
                die("one wrong bit in a file");
            disk[i + 100] ^= 1;
            bad_from = i;
            bad_to = i + 512;
            if (!read_disk(NULL, &r))
                die("the disk was refused");
            if (!strcmp(expect, "error") ? r.errors != 1 : (r.errors || r.hash != good.hash))
                die("one unreadable place in a file");
            restore();
        }
    }
    if (!found)
        die("the marked file is not on the disk");
    printf("one wrong bit or an unreadable place in a file, %d places: %s\n", found, expect);
}

static void supers(void) {
    walk_result r;
    disk[superblock_addrs[0] + 300] ^= 1;
    must_match("the first superblock is damaged");
    super()->magic = 0;
    if (read_disk(NULL, &r))
        die("a disk that is no longer btrfs was read");
    restore();
    disk[superblock_addrs[1] + 300] ^= 1;
    must_match("the second superblock is damaged");
    disk[superblock_addrs[0] + 300] ^= 1;
    if (read_disk(NULL, &r))
        die("a disk without a good superblock was read");
    restore();
    printf("no good superblock, or another filesystem: refused\n");
}

// Someone else's disk can hold anything, with checksums that fit. The sanitizers catch a read outside its block.
static void fuzz(unsigned int seed, int rounds) {
    int read = 0;
    srand(seed);
    for (int n = 0; n < rounds; n++) {
        walk_result r;
        int blocks = 1 + rand() % 4;
        uint64_t changed[4];
        for (int b = 0; b < blocks; b++) {
            size_t pick;
            do
                pick = (size_t)rand() % place_count;
            while (!places[pick].used);
            changed[b] = places[pick].address;
            for (int k = 1 + rand() % 6; k > 0; k--) {
                // most changes hit the header and the list of items
                uint32_t at = 32 + (uint32_t)rand() % (rand() % 3 ? 600 : node_size - 32);
                uint8_t value = rand() % 3 ? (uint8_t)rand() : (rand() % 2 ? 0xff : 0);
                for (size_t j = 0; j < place_count; j++) {
                    if (places[j].address == changed[b])
                        disk[places[j].offset + at] = value;
                }
            }
            for (size_t j = 0; j < place_count; j++) {
                if (places[j].address == changed[b])
                    fix_csum(disk + places[j].offset, node_size);
            }
        }
        if (rand() % 8 == 0) {
            disk[superblock_addrs[0] + 32 + (uint32_t)rand() % 3500] = (uint8_t)rand();
            fix_csum((uint8_t*)super(), sizeof(superblock));
        }
        alarm(20);
        read += read_disk(NULL, &r);
        alarm(0);
        memcpy(super(), original + superblock_addrs[0], sizeof(superblock));
        for (int b = 0; b < blocks; b++) {
            for (size_t j = 0; j < place_count; j++) {
                if (places[j].address == changed[b])
                    memcpy(disk + places[j].offset, original + places[j].offset, node_size);
            }
        }
    }
    printf("%d disks with made-up tree blocks: %d were read in part, none did harm\n", rounds, read);
}

int main(int argc, char** argv) {
    FILE* f = argc > 2 ? fopen(argv[1], "rb") : NULL;
    if (!f)
        return 2;
    setvbuf(stdout, NULL, _IONBF, 0);
    fseek(f, 0, SEEK_END);
    disk_size = (size_t)ftell(f);
    rewind(f);
    disk = malloc(disk_size);
    original = malloc(disk_size);
    if (fread(disk, 1, disk_size, f) != disk_size)
        return 2;
    fclose(f);
    memcpy(original, disk, disk_size);
    media.LastBlock = disk_size / media.BlockSize - 1;
    boot_services.AllocatePool = allocate_pool;
    boot_services.FreePool = free_pool;
    boot_services.OpenProtocol = open_protocol;
    boot_services.CloseProtocol = close_protocol;
    boot_services.LocateHandleBuffer = locate_handles;
    boot_services.InstallProtocolInterface = install;
    boot_services.InstallMultipleProtocolInterfaces = (void*)install_many;
    find_places();

    verbose = !strcmp(argv[2], "list");
    if (!read_disk(!strcmp(argv[2], "copy") ? argv[3] : NULL, &good) || good.errors)
        die("the good disk could not be read");
    if (!strcmp(argv[2], "owners"))
        owners();
    else if (!strcmp(argv[2], "metadata"))
        metadata();
    else if (!strcmp(argv[2], "both"))
        both();
    else if (!strcmp(argv[2], "data"))
        data(argv[3], argv[4]);
    else if (!strcmp(argv[2], "supers"))
        supers();
    else if (!strcmp(argv[2], "fuzz"))
        fuzz((unsigned int)atoi(argv[3]), atoi(argv[4]));
    return 0;
}
