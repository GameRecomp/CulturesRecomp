/* SPDX-License-Identifier: MIT */
/* What the harness needs of the runtime (runtime/rust): the CPU state of cpu.rs, guest memory and
 * the loader of native code. */
#ifndef RC_DIFFTEST_RT_H
#define RC_DIFFTEST_RT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct rc_cpu {
    uint32_t r[8];
    uint8_t cf, pf, af, zf, sf, of, df, pad;
    double st[8];
    uint8_t top;
    uint16_t fpu_control, fpu_status, fpu_tag;
    uint32_t fs_base, eip;
    uint8_t *mem;
    const void *const *helpers;
    uint64_t mm[8];
} rc_cpu;

typedef void (*rc_fn)(rc_cpu *c);
typedef struct rc_fn_entry {
    uint32_t addr;
    rc_fn fn;
} rc_fn_entry;

typedef struct rc_native_image {
    const rc_fn_entry *table;
    uint32_t count;
    const char *const *modules;
    const uint8_t *code;
    size_t code_size;
} rc_native_image;

extern uint8_t *rc_mem_base;
bool rc_mem_reserve(uint64_t size);
bool rc_mem_commit(uint32_t addr, uint32_t len);
void rc_set_lifted(const rc_fn_entry *table, uint32_t count);
void rc_native_bind(rc_cpu *c);
bool rc_native_open(const uint8_t *blob, size_t size, rc_native_image *img, char *err, size_t errn);
#if defined(__EMSCRIPTEN__)
bool rc_wasm_open(const uint8_t *tables, size_t size, uint32_t table_base, rc_native_image *img, char *err,
                  size_t errn);
const uint32_t *rc_wasm_helpers(void);
#endif

static inline void *rc_ptr(uint32_t a) { return rc_mem_base + a; }

static inline uint32_t rc_eflags(const rc_cpu *c)
{
    return (uint32_t)c->cf | 0x2u | ((uint32_t)c->pf << 2) | ((uint32_t)c->af << 4) | ((uint32_t)c->zf << 6) |
           ((uint32_t)c->sf << 7) | ((uint32_t)c->df << 10) | ((uint32_t)c->of << 11);
}

static inline void rc_set_eflags(rc_cpu *c, uint32_t f)
{
    c->cf = f & 1;
    c->pf = (f >> 2) & 1;
    c->af = (f >> 4) & 1;
    c->zf = (f >> 6) & 1;
    c->sf = (f >> 7) & 1;
    c->df = (f >> 10) & 1;
    c->of = (f >> 11) & 1;
}

#endif
