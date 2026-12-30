#pragma once

#include <string_view>

typedef struct {
    unsigned int x;
    unsigned int y;
} text_pos;

EFI_STATUS info_register(EFI_BOOT_SERVICES* bs);

void print_error(const char* func, EFI_STATUS Status);
void print_string(std::string_view s);
void draw_text_ft(std::string_view s, text_pos& p, uint32_t bg_colour, uint32_t fg_colour);
void init_gop_console();
// One line in the top right corner. It stays there until the text below it scrolls.
void print_corner(std::string_view s);

typedef void (*plot_func)(int x, int y, uint32_t colour, float alpha);
void set_text_style(unsigned int pixels, bool semibold);
int text_width(std::string_view s);
int draw_label(std::string_view s, int x, int baseline, int max, uint32_t colour, plot_func plot);
EFI_STATUS load_font();

extern bool gop_console;
