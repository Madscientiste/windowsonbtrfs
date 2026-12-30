// The processor's own instructions that a normal program may not use. The test stops before they matter.
#pragma once
#include <cpuid.h>
#include <stdint.h>
#include <string.h>
#include <x86intrin.h>
#undef __cpuid
static inline void __cpuid(int* r, int leaf) { __cpuidex(r, leaf, 0); }
static inline uint64_t __readmsr(uint32_t) { return 0; }
static inline void __writemsr(uint32_t, uint64_t) {}
static inline uint64_t __readcr0() { return 0; }
static inline uint64_t __readcr2() { return 0; }
static inline uint64_t __readcr3() { return 0; }
static inline uint64_t __readcr4() { return 0; }
static inline void __writecr0(uint64_t) {}
static inline void __writecr3(uint64_t) {}
static inline void __writecr4(uint64_t) {}
static inline uint32_t __indword(uint16_t) { return 0xffffffff; }
static inline void __outdword(uint16_t, uint32_t) {}
static inline void __outbyte(uint16_t, uint8_t) {}
