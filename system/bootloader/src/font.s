.section ".rodata", "r"

.global _font_regular
_font_regular:
.incbin "../selawk.ttf"

.global _font_semibold
_font_semibold:
.incbin "../selawksb.ttf"

.global _font_end
_font_end:
