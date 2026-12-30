/* The graphical boot menu, in Microsoft's Fluent style. The first page lists every Windows. Like Windows'
 * own recovery options, the snapshots are one step away: a second page lists them for each Windows.
 * menu.cpp calls it. */

#include <string.h>
#include <xmmintrin.h>
#include "quibble.h"
#include "misc.h"
#include "x86.h"
#include "print.h"
#include "start/bootlog.h"

extern void* framebuffer;
extern EFI_GRAPHICS_OUTPUT_MODE_INFORMATION gop_info;

// Fluent's dark theme. Cards and borders are white with a low alpha.
static constexpr uint32_t WHITE = 0xffffff, SOFT = 0xc8c8c8, DIM = 0x9a9a9a, ACCENT = 0x60cdff;
static constexpr uint32_t LOGO = 0x0078d4;
static constexpr int FRAME = 33; // ms

enum class row_type { windows, more, header, snapshot };

struct row {
    row_type type;
    unsigned int option; // for a header, the Windows it names
};

struct point {
    float x, y;
};

struct page {
    row* rows;
    unsigned int num, selected;
    bool snapshots;
    float top, room; // of the list, in design pixels
    float highlight, highlight_h, scroll; // positions in the list, so they can slide between rows
};

static int width, height, pitch;
static uint32_t* canvas;     // what is being drawn: shadow_fb while a frame is made
static uint32_t* background; // the empty screen, drawn once
static float unit;           // size of one pixel of the 1080-line design
static int left, column;     // the column that holds everything
static int clip_top, clip_bottom;
static float fade = 1;       // of everything drawn, for the change of page

static int px(float n) {
    return (int)((n * unit) + 0.5f);
}

static float root(float n) {
    return _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(n)));
}

static float clamp(float n) {
    return n < 0 ? 0 : n > 1 ? 1 : n;
}

static uint32_t mix(uint32_t a, uint32_t b, float t) {
    uint32_t out = 0;

    for (int shift = 0; shift < 24; shift += 8) {
        float x = (a >> shift) & 0xff, y = (b >> shift) & 0xff;

        out |= (uint32_t)(x + ((y - x) * t) + 0.5f) << shift;
    }

    return out;
}

static void dot(int x, int y, uint32_t colour, float alpha) {
    alpha *= fade;

    if (x >= 0 && y >= clip_top && x < width && y < clip_bottom && alpha > 0)
        canvas[(y * pitch) + x] = mix(canvas[(y * pitch) + x], colour, alpha > 1 ? 1 : alpha);
}

// A rounded box. stroke 0 fills it, more draws only its border.
static void box(float x, float y, float w, float h, float r, uint32_t colour, float alpha = 1, float stroke = 0) {
    float cx = x + (w / 2), cy = y + (h / 2);

    for (int j = (int)y - 1; j <= (int)(y + h) + 1; j++) {
        for (int i = (int)x - 1; i <= (int)(x + w) + 1; i++) {
            // distance from the edge, negative inside
            float dx = i + 0.5f - cx, dy = j + 0.5f - cy;

            dx = (dx < 0 ? -dx : dx) - (w / 2) + r;
            dy = (dy < 0 ? -dy : dy) - (h / 2) + r;

            float out = root(((dx > 0 ? dx * dx : 0) + (dy > 0 ? dy * dy : 0)));
            float in = dx > dy ? dx : dy;
            float d = out + (in < 0 ? in : 0) - r;
            float cover = clamp(0.5f - d);

            if (stroke > 0)
                cover -= clamp(0.5f - d - stroke);

            dot(i, j, colour, cover * alpha);
        }
    }
}

// A line with round ends.
static void line(point a, point b, float thick, uint32_t colour) {
    float r = thick / 2, vx = b.x - a.x, vy = b.y - a.y, len2 = (vx * vx) + (vy * vy);
    float x0 = a.x < b.x ? a.x : b.x, x1 = a.x < b.x ? b.x : a.x, y0 = a.y < b.y ? a.y : b.y, y1 = a.y < b.y ? b.y : a.y;

    for (int j = (int)(y0 - r) - 1; j <= (int)(y1 + r) + 1; j++) {
        for (int i = (int)(x0 - r) - 1; i <= (int)(x1 + r) + 1; i++) {
            float fx = i + 0.5f - a.x, fy = j + 0.5f - a.y;
            float t = clamp(((fx * vx) + (fy * vy)) / len2);
            float dx = fx - (t * vx), dy = fy - (t * vy);

            dot(i, j, colour, clamp(0.5f + r - root((dx * dx) + (dy * dy))));
        }
    }
}

enum class arrow { up, down, right };

static void chevron(float x, float y, arrow way, uint32_t colour) {
    float s = 5 * unit, w = 1.6f * unit, tip = way == arrow::up ? -s / 2 : s / 2;

    if (way == arrow::right) {
        line({ x - tip, y - s }, { x + tip, y }, w, colour);
        line({ x - tip, y + s }, { x + tip, y }, w, colour);
    } else {
        line({ x - s, y - tip }, { x, y + tip }, w, colour);
        line({ x + s, y - tip }, { x, y + tip }, w, colour);
    }
}

static void clock(float x, float y, float size, uint32_t colour) {
    float w = 1.7f * unit, cx = x + (size / 2), cy = y + (size / 2);

    box(x, y, size, size, size / 2, colour, 1, w);
    line({ cx, y + (size * 0.25f) }, { cx, cy }, w, colour);
    line({ cx, cy }, { cx + (size * 0.2f), cy }, w, colour);
}

// The corners go clockwise from the top left.
static void quad(const point (&p)[4], uint32_t colour) {
    float x0 = p[0].x < p[3].x ? p[0].x : p[3].x, x1 = p[1].x > p[2].x ? p[1].x : p[2].x;
    float y0 = p[0].y < p[1].y ? p[0].y : p[1].y, y1 = p[2].y > p[3].y ? p[2].y : p[3].y;

    for (int j = (int)y0 - 1; j <= (int)y1 + 1; j++) {
        for (int i = (int)x0 - 1; i <= (int)x1 + 1; i++) {
            float cover = 1;

            for (int n = 0; n < 4; n++) {
                const point &a = p[n], &b = p[(n + 1) % 4];
                float vx = b.x - a.x, vy = b.y - a.y;
                float c = clamp(((((j + 0.5f - a.y) * vx) - ((i + 0.5f - a.x) * vy)) / root((vx * vx) + (vy * vy))) + 0.5f);

                if (c < cover)
                    cover = c;
            }

            dot(i, j, colour, cover);
        }
    }
}

// The shapes come from Microsoft's vector files of the two logos.
static void logo(float x, float y, float size, bool windows10) {
    static constexpr point ten[4][4] = {
        { { 0, 12.402f }, { 35.687f, 7.542f }, { 35.703f, 41.965f }, { 0.033f, 42.168f } },
        { { 39.996f, 6.906f }, { 87.314f, 0 }, { 87.314f, 41.527f }, { 39.996f, 41.903f } },
        { { 0.026f, 45.7f }, { 35.67f, 45.931f }, { 35.698f, 80.384f }, { 0.028f, 75.48f } },
        { { 39.93f, 46.178f }, { 87.325f, 46.255f }, { 87.314f, 87.595f }, { 39.996f, 80.917f } },
    };

    if (windows10) {
        for (const auto& pane : ten) {
            point p[4];

            for (int i = 0; i < 4; i++) {
                p[i] = { x + (pane[i].x * size / 88), y + (pane[i].y * size / 88) };
            }

            quad(p, LOGO);
        }

        return;
    }

    // whole pixels keep the four squares sharp
    int gap = (int)((size * 253 / 4875) + 0.5f);

    if (gap < 1)
        gap = 1;

    int pane = ((int)(size + 0.5f) - gap) / 2;

    for (int i = 0; i < 4; i++) {
        box((int)x + ((i & 1) * (pane + gap)), (int)y + ((i >> 1) * (pane + gap)), pane, pane, 0, LOGO);
    }
}

// Returns the width in pixels. max is in design pixels.
static int text(std::string_view s, float x, float baseline, float size, uint32_t colour, bool semibold = false, float max = 2000) {
    set_text_style(px(size), semibold);

    return draw_label(s, (int)x, (int)(baseline + 0.5f), px(max), colour, dot);
}

// Close to Fluent's "Mica": dark grey, with a little blue from Windows' own colour.
static void draw_background() {
    uint32_t noise = 1;

    for (int y = 0; y < height; y++) {
        for (int x = 0; x < width; x++) {
            float fx = (float)(x - (width / 2)) / height, fy = ((float)y / height) - 1.15f;
            float glow = clamp(1 - (((fx * fx) + (fy * fy)) / 1.3f));
            uint32_t out = 0;

            // a little noise hides the steps between the dark shades
            noise = (noise * 1664525) + 1013904223;
            float grain = ((noise >> 24) / 255.0f) - 0.5f;

            for (int shift = 0; shift < 24; shift += 8) {
                float v = ((0x1c1e22 >> shift) & 0xff) + (((LOGO >> shift) & 0xff) * glow * glow * 0.16f) + grain;

                out |= (uint32_t)(v < 0 ? 0 : v > 255 ? 255 : v) << shift;
            }

            background[(y * pitch) + x] = out;
        }
    }
}

static float row_height(const row& r) {
    switch (r.type) {
        case row_type::windows:
            return 96;
        case row_type::more:
            return 72;
        case row_type::header:
            return 44;
        default:
            return 60;
    }
}

// Top of row n, in design pixels from the top of the list.
static float row_top(const row* rows, unsigned int n) {
    float y = 0;

    for (unsigned int i = 0; i < n; i++) {
        y += row_height(rows[i]) + (rows[i].type == row_type::windows ? 8 : 4);

        // some air before "Snapshots", and before the next Windows on the snapshots page
        if (rows[i + 1].type == row_type::more || rows[i + 1].type == row_type::header)
            y += 24;
    }

    return y;
}

static float list_height(const page& p) {
    return row_top(p.rows, p.num - 1) + row_height(p.rows[p.num - 1]);
}

static float wanted_scroll(const page& p) {
    unsigned int first = p.selected;

    // the name of the Windows stays in view above its first snapshot
    if (first > 0 && p.rows[first - 1].type == row_type::header)
        first--;

    float y = row_top(p.rows, first), end = row_top(p.rows, p.selected) + row_height(p.rows[p.selected]);

    if (y < p.scroll)
        return y;

    return end > p.scroll + p.room ? end - p.room : p.scroll;
}

static void settle(page& p) {
    p.highlight = row_top(p.rows, p.selected);
    p.highlight_h = row_height(p.rows[p.selected]);
    p.scroll = wanted_scroll(p);
}

static void move(page& p, int step) {
    do {
        p.selected = (p.selected + p.num + step) % p.num;
    } while (p.rows[p.selected].type == row_type::header);
}

static bool is_windows_10(const char* name) {
    return !strncmp(name, "Windows 10", 10);
}

static float key_cap(float x, float y, const char* name, const char* meaning) {
    float h = 32 * unit, w = 60 * unit;

    if (name[0]) {
        set_text_style(px(16), false);
        w = text_width(name) + (22 * unit);
    }

    box(x, y, w, h, 4 * unit, WHITE, 0.06f);
    box(x, y, w, h, 4 * unit, WHITE, 0.10f, unit);

    if (name[0])
        text(name, x + (11 * unit), y + (21.5f * unit), 16, SOFT);
    else {
        chevron(x + (19 * unit), y + (h / 2), arrow::up, SOFT);
        chevron(x + (41 * unit), y + (h / 2), arrow::down, SOFT);
    }

    x += w + (10 * unit);

    return x + text(meaning, x, y + (22 * unit), 18, DIM) + (32 * unit);
}

static void draw_row(const page& p, unsigned int i, const boot_option* options, float y) {
    const row& r = p.rows[i];
    const boot_option& o = options[r.option];
    float h = row_height(r) * unit, x = left, middle = y + (h / 2);

    if (r.type == row_type::header) {
        logo(x + (2 * unit), y + (5 * unit), 20 * unit, is_windows_10(o.name));
        text(o.name, x + (34 * unit), y + (22 * unit), 20, WHITE, true, 900);
        return;
    }

    box(x, y, column, h, 8 * unit, WHITE, i == p.selected ? 0.10f : 0.04f);
    box(x, y, column, h, 8 * unit, WHITE, 0.06f, unit);

    if (r.type == row_type::snapshot) {
        text(o.name, x + (24 * unit), middle + (7 * unit), 20, WHITE, false, 270);

        if (o.detail)
            text(o.detail, x + (310 * unit), middle + (7 * unit), 18, SOFT, false, 640);

        return;
    }

    bool windows = r.type == row_type::windows;
    const char* name = windows ? o.name : "Snapshots";
    const char* detail = windows ? o.detail : nullptr;

    if (windows)
        logo(x + (28 * unit), middle - (20 * unit), 40 * unit, is_windows_10(name));
    else {
        clock(x + (35 * unit), middle - (13 * unit), 26 * unit, WHITE);
        chevron(x + column - (30 * unit), middle, arrow::right, SOFT);
    }

    text(name, x + (96 * unit), middle + ((detail ? -3 : 8) * unit), windows ? 24 : 20, WHITE, windows, 820);

    if (detail)
        text(detail, x + (96 * unit), middle + (21 * unit), 17, SOFT, false, 820);
}

static void draw_countdown(const char* name, float y, float remaining, unsigned int seconds) {
    char s[40], *e = stpcpy(s, " starts in ");

    e = dec_to_str(e, seconds);
    stpcpy(e, seconds == 1 ? " second" : " seconds");

    set_text_style(px(18), false);

    int w = text_width(s), w_name = text_width(name), max = column / 2;

    if (w_name > max - w)
        w_name = max - w;

    text(name, left + column - w - w_name, y + (22 * unit), 18, SOFT, false, (w_name / unit) + 1);
    text(s, left + column - w, y + (22 * unit), 18, SOFT);

    // Fluent's progress bar: a thin track, and a thicker part on it
    box(left, y - (27 * unit), column, unit, 0, WHITE, 0.25f);
    box(left, y - (28 * unit), column * remaining, 3 * unit, 1.5f * unit, ACCENT);
}

// enter goes from 0 to 1 while a new page comes in.
static void draw(const page& p, const boot_option* options, float enter, float remaining, unsigned int seconds) {
    int x0 = left - px(40), x1 = left + column + px(40);
    float title = p.top - 60, top = p.top - p.scroll + ((1 - enter) * 40), foot = height - (100 * unit);
    const row& chosen = p.rows[p.selected];

    if (x0 < 0)
        x0 = 0;

    if (x1 > width)
        x1 = width;

    canvas = (uint32_t*)shadow_fb;

    for (int y = 0; y < height; y++) {
        memcpy(canvas + (y * pitch) + x0, background + (y * pitch) + x0, (x1 - x0) * sizeof(uint32_t));
    }

    clip_top = 0;
    clip_bottom = height;
    fade = enter;

    text(p.snapshots ? "Snapshots" : "Choose an operating system", left, (title + 20) * unit, 40, WHITE, true);

    if (!p.snapshots)
        text(bootlog_trouble(), left, (title - 34) * unit, 18, SOFT, false, column / unit);

    clip_top = px(p.top - 1);
    clip_bottom = px(p.top + p.room + 1);

    for (unsigned int i = 0; i < p.num; i++) {
        float y = row_top(p.rows, i);

        if (y + row_height(p.rows[i]) >= p.scroll - 1 && y <= p.scroll + p.room + 1)
            draw_row(p, i, options, (top + y) * unit);
    }

    float y = (top + p.highlight) * unit, h = p.highlight_h * unit, bar = h * 0.36f;

    // like a selected row in Windows: a lighter card and this bar, without a border
    box(left + unit, y + ((h - bar) / 2), 3 * unit, bar, 1.5f * unit, ACCENT);

    clip_top = 0;
    clip_bottom = height;

    // where there is more than fits
    if (p.scroll > 1)
        chevron(left + (column / 2), (p.top - 16) * unit, arrow::up, SOFT);

    if (list_height(p) > p.scroll + p.room + 1)
        chevron(left + (column / 2), (p.top + p.room + 18) * unit, arrow::down, SOFT);

    fade = 1;

    if (remaining > 0)
        draw_countdown(options[chosen.option].name, foot, remaining, seconds);

    float x = key_cap(left, foot, "", "Choose");

    x = key_cap(x, foot, "Enter", chosen.type == row_type::more ? "Open" : "Start");
    key_cap(x, foot, "Esc", p.snapshots ? "Back" : "Leave");

    for (int y = 0; y < height; y++) {
        memcpy((uint32_t*)framebuffer + (y * pitch) + x0, canvas + (y * pitch) + x0, (x1 - x0) * sizeof(uint32_t));
    }
}

// Splits the options over the two pages. rows has room for all of them.
static void make_pages(const boot_option* options, unsigned int num, unsigned int selected, row* rows, page& home, page& snapshots) {
    float screen = height / unit;

    home.rows = rows;

    for (unsigned int i = 0; i < num; i++) {
        if (options[i].snapshot)
            continue;

        if (i == selected)
            home.selected = home.num;

        rows[home.num++] = { row_type::windows, i };
    }

    snapshots.rows = rows + home.num + 1;
    snapshots.snapshots = true;

    for (unsigned int i = 1; i < num; i++) {
        if (!options[i].snapshot)
            continue;

        if (!options[i - 1].snapshot)
            snapshots.rows[snapshots.num++] = { row_type::header, i - 1 };

        snapshots.rows[snapshots.num++] = { row_type::snapshot, i };
    }

    if (snapshots.num > 0) {
        rows[home.num++] = { row_type::more, 0 };
        snapshots.selected = 1;
        snapshots.top = 200;
        snapshots.room = screen - snapshots.top - 180;
        settle(snapshots);
    }

    // the first page is short, so it sits a little above the middle
    home.top = ((screen - list_height(home)) / 2) - 20;

    if (home.top < 180)
        home.top = 180;

    home.room = screen - home.top - 180;
    settle(home);
}

EFI_STATUS run_picker(const boot_option* options, unsigned int num, unsigned int* selected, unsigned int timeout) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_STATUS Status;
    EFI_EVENT evt;
    EFI_PHYSICAL_ADDRESS addr;
    row* rows;
    page home = {}, snapshots = {};
    page* p = &home;
    unsigned int total = timeout * 1000, passed = 0;
    float enter = 1;
    bool counting = true, dirty = true;

    width = gop_info.HorizontalResolution;
    height = gop_info.VerticalResolution;
    pitch = gop_info.PixelsPerScanLine;
    unit = height / 1080.0f;

    // keep it readable on small screens
    if (unit < 0.7f)
        unit = 0.7f;

    column = px(980);

    if (column > width * 9 / 10)
        column = width * 9 / 10;

    left = (width - column) / 2;

    // each Windows can need a header too, and there is one "Snapshots" row
    Status = bs->AllocatePool(EfiLoaderData, sizeof(row) * ((num * 2) + 1), (void**)&rows);
    if (EFI_ERROR(Status))
        return Status;

    Status = bs->AllocatePages(AllocateAnyPages, EfiLoaderData, page_count((size_t)pitch * height * sizeof(uint32_t)), &addr);
    if (EFI_ERROR(Status)) {
        bs->FreePool(rows);
        return Status;
    }

    background = (uint32_t*)(uintptr_t)addr;
    draw_background();
    memcpy(framebuffer, background, (size_t)pitch * height * sizeof(uint32_t));
    make_pages(options, num, *selected, rows, home, snapshots);

    auto open = [&](page& next) {
        p = &next;
        settle(*p);
        enter = 0;
    };

    Status = bs->CreateEvent(EVT_TIMER, TPL_CALLBACK, NULL, NULL, &evt);
    if (EFI_ERROR(Status))
        goto end;

    Status = bs->SetTimer(evt, TimerPeriodic, FRAME * 10000);

    while (!EFI_ERROR(Status)) {
        UINTN index;
        EFI_EVENT events[] = { systable->ConIn->WaitForKey, evt };
        EFI_INPUT_KEY key;

        if (counting || dirty) {
            float left_part = counting ? 1 - ((float)passed / total) : 0;

            draw(*p, options, enter, left_part, (total - passed + 999) / 1000);
            dirty = false;
        }

        Status = bs->WaitForEvent(2, events, &index);
        if (EFI_ERROR(Status))
            break;

        if (index == 1) {
            float y = row_top(p->rows, p->selected), h = row_height(p->rows[p->selected]), s = wanted_scroll(*p);

            if (p->highlight != y || p->highlight_h != h || p->scroll != s || enter != 1) {
                auto slide = [](float from, float to, float near = 0.5f) {
                    float d = to - from;

                    return d < near && d > -near ? to : from + (d * 0.45f);
                };

                p->highlight = slide(p->highlight, y);
                p->highlight_h = slide(p->highlight_h, h);
                p->scroll = slide(p->scroll, s);
                enter = slide(enter, 1, 0.02f);
                dirty = true;
            }

            if (counting) {
                passed += FRAME;

                if (passed >= total)
                    break;
            }

            continue;
        }

        Status = systable->ConIn->ReadKeyStroke(systable->ConIn, &key);
        if (Status == EFI_NOT_READY) {
            Status = EFI_SUCCESS;
            continue;
        } else if (EFI_ERROR(Status))
            break;

        counting = false;
        dirty = true;

        if (key.UnicodeChar == 0xd || key.ScanCode == 3) { // enter or right
            if (p->rows[p->selected].type != row_type::more)
                break;

            open(snapshots);
        } else if (key.ScanCode == 2) // down
            move(*p, 1);
        else if (key.ScanCode == 1) // up
            move(*p, -1);
        else if (p->snapshots && (key.ScanCode == 0x17 || key.ScanCode == 4)) // escape or left
            open(home);
        else if (key.ScanCode == 0x17) { // escape
            Status = EFI_ABORTED;
            break;
        }
    }

    *selected = p->rows[p->selected].option;
    bs->SetTimer(evt, TimerCancel, 0);
    bs->CloseEvent(evt);

end:
    bs->FreePages(addr, page_count((size_t)pitch * height * sizeof(uint32_t)));
    bs->FreePool(rows);
    init_gop_console(); // back to the console's text size

    return Status;
}

// SPDX-License-Identifier: LGPL-3.0-or-later
