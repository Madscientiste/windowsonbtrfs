/* The graphical boot menu: every Windows, with its snapshots below it on a timeline.
 * build-quibble.sh copies this file into Quibble's sources; patches/snapshot-menu.patch calls it. */

#include <string.h>
#include <xmmintrin.h>
#include "quibble.h"
#include "misc.h"
#include "x86.h"
#include "print.h"

extern void* framebuffer;
extern EFI_GRAPHICS_OUTPUT_MODE_INFORMATION gop_info;

static constexpr uint32_t WHITE = 0xf4f6fb, SOFT = 0xb4bccb, DIM = 0x7b8496, LINE = 0x2b3240;
static constexpr uint32_t CARD = 0x151a24, CARD_ON = 0x1f2635, ACCENT_A = 0x8b7bff, ACCENT_B = 0x38d0e6;
static constexpr int FRAME = 33; // ms

static int width, height, pitch;
static uint32_t* canvas;     // what is being drawn: shadow_fb while a frame is made
static uint32_t* background; // the empty screen, drawn once
static float unit;           // size of one pixel of the 1080-line design
static int left, column;     // the column that holds everything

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
    if (x >= 0 && y >= 0 && x < width && y < height && alpha > 0)
        canvas[(y * pitch) + x] = mix(canvas[(y * pitch) + x], colour, alpha > 1 ? 1 : alpha);
}

// A rounded box, filled from colour a to colour b. stroke 0 fills it, more draws only its border.
static void box(float x, float y, float w, float h, float r, uint32_t a, uint32_t b, float alpha = 1, float stroke = 0) {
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

            dot(i, j, a == b ? a : mix(a, b, clamp((i - x) / w)), cover * alpha);
        }
    }
}

static void triangle(int x, int y, int size, bool up, uint32_t colour) {
    for (int j = 0; j < size; j++) {
        int half = up ? j : size - 1 - j;

        for (int i = -half; i <= half; i++)
            dot(x + i, y + j, colour, 1);
    }
}

static int text(std::string_view s, int x, int baseline, float size, uint32_t colour) {
    text_pos p = { (unsigned int)x, (unsigned int)baseline };

    set_text_size(px(size));
    draw_text_ft(s, p, NO_BACKGROUND, colour);

    return p.x;
}

static int text_right(std::string_view s, int x, int baseline, float size, uint32_t colour) {
    set_text_size(px(size));
    x -= text_width(s);
    text(s, x, baseline, size, colour);

    return x;
}

static void draw_background() {
    uint32_t noise = 1;

    for (int y = 0; y < height; y++) {
        for (int x = 0; x < width; x++) {
            float fx = (float)x / height, fy = (float)y / height, wide = (float)width / height;
            float ax = fx - (0.12f * wide), ay = fy + 0.15f, bx = fx - (0.98f * wide), by = fy - 1.1f;
            float a = clamp(1 - (((ax * ax) + (ay * ay)) / 0.9f)), b = clamp(1 - (((bx * bx) + (by * by)) / 0.8f));
            uint32_t out = 0;

            // a little noise hides the steps between the dark shades
            noise = (noise * 1664525) + 1013904223;
            float grain = ((noise >> 24) / 255.0f) - 0.5f;

            for (int shift = 0; shift < 24; shift += 8) {
                float v = (0x0c0a0a >> (16 - shift)) & 0xff;

                v += (((ACCENT_A >> shift) & 0xff) * a * a * 0.17f) + (((ACCENT_B >> shift) & 0xff) * b * b * 0.10f) + grain;
                out |= (uint32_t)(v < 0 ? 0 : v > 255 ? 255 : v) << shift;
            }

            background[(y * pitch) + x] = out;
        }
    }
}

static float row_height(const boot_option& o) {
    return o.snapshot ? 64 : 92;
}

// Top of row n, in design pixels from the top of the list.
static float row_top(const boot_option* options, unsigned int n) {
    float y = 0;

    for (unsigned int i = 0; i < n; i++) {
        y += row_height(options[i]) + (options[i].snapshot ? 4 : 12);

        if (!options[i + 1].snapshot && options[i].snapshot)
            y += 24;
    }

    return y;
}

static int key_cap(int x, int y, const char* name, const char* meaning) {
    int h = px(34), w;

    set_text_size(px(19));
    w = name[0] ? text_width(name) + px(24) : px(58);

    box(x, y, w, h, px(9), CARD_ON, CARD_ON);
    box(x, y, w, h, px(9), LINE, LINE, 1, unit < 1 ? 1 : unit);

    if (name[0])
        text(name, x + px(12), y + px(24), 19, SOFT);
    else {
        triangle(x + px(19), y + px(13), px(8), true, SOFT);
        triangle(x + px(39), y + px(13), px(8), false, SOFT);
    }

    return text(meaning, x + w + px(12), y + px(24), 21, DIM) + px(36);
}

// highlight and scroll are positions in the list, so both can slide between rows.
static void draw(const boot_option* options, unsigned int num, unsigned int selected, float highlight,
                 float highlight_h, float scroll, float list_top, float list_h, float remaining, unsigned int seconds) {
    void* screen = framebuffer;
    int x0 = left - px(40), x1 = left + column + px(40);

    if (x0 < 0)
        x0 = 0;

    if (x1 > width)
        x1 = width;

    framebuffer = shadow_fb;
    canvas = (uint32_t*)shadow_fb;

    for (int y = 0; y < height; y++) {
        memcpy(canvas + (y * pitch) + x0, background + (y * pitch) + x0, (x1 - x0) * sizeof(uint32_t));
    }

    {
        int s = px(20), gap = px(5), x = left, y = px(118);

        for (int i = 0; i < 4; i++) {
            box(x + ((i & 1) * (s + gap)), y + ((i >> 1) * (s + gap)), s, s, px(5), mix(ACCENT_A, ACCENT_B, i * 0.33f), mix(ACCENT_A, ACCENT_B, (i * 0.33f) + 0.01f));
        }

        text("Start Windows", left + px(70), px(142), 42, WHITE);
        text("Something broke? Pick a snapshot to go back to that moment.", left + px(71), px(174), 22, DIM);
    }

    float top = list_top - scroll;

    if (highlight + highlight_h > scroll && highlight < scroll + list_h) {
        float x = options[selected].snapshot ? 44 : 0;
        float y = (top + highlight) * unit, h = highlight_h * unit, w = column - (x * unit);

        box(left + (x * unit), y, w, h, px(16), CARD_ON, CARD_ON);
        box(left + (x * unit), y, w, h, px(16), ACCENT_A, ACCENT_B, 1, 2 * unit < 1.5f ? 1.5f : 2 * unit);
    }

    for (unsigned int i = 0; i < num; i++) {
        const auto& o = options[i];
        float y = row_top(options, i), h = row_height(o);
        bool on = i == selected;

        if (y < scroll - 1 || y + h > scroll + list_h + 1)
            continue;

        y += top;

        if (!o.snapshot) {
            if (!on)
                box(left, y * unit, column, h * unit, px(16), CARD, CARD, 0.75f);

            text(o.name, left + px(28), px(y + 57), 31, on ? WHITE : SOFT);
            text_right(o.detail ? o.detail : "", left + column - px(28), px(y + 55), 21, DIM);
        } else {
            float cx = left + px(22), cy = (y + (h / 2)) * unit, r = on ? 7 * unit : 5 * unit;
            bool last = i + 1 == num || !options[i + 1].snapshot;

            box(cx - unit, (y - 6) * unit, 2 * unit, (last ? (h / 2) + 6 : h + 6) * unit, 0, LINE, LINE);
            box(cx - r, cy - r, 2 * r, 2 * r, r, on ? ACCENT_B : DIM, on ? ACCENT_B : DIM);

            int end = text(o.name, left + px(72), px(y + 41), 25, on ? WHITE : SOFT);

            if (o.detail)
                text(o.detail, end + px(22), px(y + 41), 21, DIM);
        }
    }

    // where there is more than fits
    if (scroll > 1)
        triangle(left + (column / 2), px(list_top - 22), px(9), true, DIM);

    if (row_top(options, num - 1) + row_height(options[num - 1]) > scroll + list_h + 1)
        triangle(left + (column / 2), px(list_top + list_h + 12), px(9), false, DIM);

    int foot = height - px(112);

    if (remaining > 0) {
        char s[40], *p = stpcpy(s, "Starts by itself in ");

        p = dec_to_str(p, seconds);
        stpcpy(p, seconds == 1 ? " second" : " seconds");
        box(left, foot - px(28), column, px(4), px(2), LINE, LINE);
        box(left, foot - px(28), column * remaining, px(4), px(2), ACCENT_A, ACCENT_B);
        text_right(s, left + column, foot + px(24), 21, SOFT);
    }

    int x = key_cap(left, foot, "", "Choose");

    x = key_cap(x, foot, "Enter", "Start");
    key_cap(x, foot, "Esc", "Leave");

    framebuffer = screen;

    for (int y = 0; y < height; y++) {
        memcpy((uint32_t*)screen + (y * pitch) + x0, canvas + (y * pitch) + x0, (x1 - x0) * sizeof(uint32_t));
    }
}

EFI_STATUS run_picker(const boot_option* options, unsigned int num, unsigned int* selected, unsigned int timeout) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_STATUS Status;
    EFI_EVENT evt;
    EFI_PHYSICAL_ADDRESS addr;
    unsigned int total = timeout * 1000, passed = 0;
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

    Status = bs->AllocatePages(AllocateAnyPages, EfiLoaderData, page_count((size_t)pitch * height * sizeof(uint32_t)), &addr);
    if (EFI_ERROR(Status))
        return Status;

    background = (uint32_t*)(uintptr_t)addr;
    draw_background();
    memcpy(framebuffer, background, (size_t)pitch * height * sizeof(uint32_t));

    float list_top = 226, list_h = (height / unit) - list_top - 190;
    float highlight = row_top(options, *selected), highlight_h = row_height(options[*selected]), scroll = 0;

    auto wanted_scroll = [&]() {
        float y = row_top(options, *selected), h = row_height(options[*selected]);

        if (y < scroll)
            return y;

        return y + h > scroll + list_h ? y + h - list_h : scroll;
    };

    scroll = wanted_scroll();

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

            draw(options, num, *selected, highlight, highlight_h, scroll, list_top, list_h, left_part, (total - passed + 999) / 1000);
            dirty = false;
        }

        Status = bs->WaitForEvent(2, events, &index);
        if (EFI_ERROR(Status))
            break;

        if (index == 1) {
            float y = row_top(options, *selected), h = row_height(options[*selected]), s = wanted_scroll();

            if (highlight != y || highlight_h != h || scroll != s) {
                auto slide = [](float from, float to) {
                    float d = to - from;

                    return d < 0.5f && d > -0.5f ? to : from + (d * 0.45f);
                };

                highlight = slide(highlight, y);
                highlight_h = slide(highlight_h, h);
                scroll = slide(scroll, s);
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

        if (key.UnicodeChar == 0xd || key.ScanCode == 3) // enter or right
            break;
        else if (key.ScanCode == 2) // down
            *selected = (*selected + 1) % num;
        else if (key.ScanCode == 1) // up
            *selected = (*selected + num - 1) % num;
        else if (key.ScanCode == 0x17) { // escape
            Status = EFI_ABORTED;
            break;
        }
    }

    bs->SetTimer(evt, TimerCancel, 0);
    bs->CloseEvent(evt);

end:
    bs->FreePages(addr, page_count((size_t)pitch * height * sizeof(uint32_t)));
    init_gop_console(); // back to the console's text size

    return Status;
}
