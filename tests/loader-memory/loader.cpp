// The loader's side of the test: its own boot(), with the screen of a laptop.
#include <stdio.h>
#include "start/boot.cpp"

extern int font_jumps;

void test_boot(EFI_SYSTEM_TABLE* st, EFI_FILE_HANDLE root, void* screen, unsigned int width, unsigned int height,
               unsigned int width_cm, EFI_REGISTRY_PROTOCOL** reg, EFI_PE_LOADER_PROTOCOL** pe) {
    static char options[] = " ", path[] = "Windows", arc[] = "btrfs(test)";
    static wchar_t fs_driver[] = L"btrfs";
    command_line cmdline = {};

    systable = st;
    gop_info.HorizontalResolution = gop_info.PixelsPerScanLine = width;
    gop_info.VerticalResolution = height;
    framebuffer_size = (size_t)width * height * 4;
    framebuffer = screen;
    st->BootServices->AllocatePages(AllocateAnyPages, EfiLoaderData, page_count(framebuffer_size),
                                    (EFI_PHYSICAL_ADDRESS*)&shadow_fb);
    memset(shadow_fb, 0, framebuffer_size);
    have_edid = true;
    edid[21] = width_cm;
    edid[22] = width_cm * height / width;
    if (EFI_ERROR(load_font()))
        return;
    // This letter is too large for FreeType's memory, so it jumps back and draws it in parts.
    static int dots;
    set_text_style(80, true);
    draw_label("@", 0, 80, 200, 0, [](int, int, uint32_t, float) { dots++; });
    if (!dots || !font_jumps) {
        printf("FAIL: the large letter has %d dots, after %d jumps\n", dots, font_jumps);
        return;
    }
    init_gop_console();
    InitializeListHead(&block_devices);
    reg_register(st->BootServices);
    pe_register(st->BootServices, 1);
    print_error("boot", boot(nullptr, st->BootServices, root, options, path, arc, *pe, *reg, &cmdline, fs_driver));
}
