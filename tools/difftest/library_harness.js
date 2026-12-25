// SPDX-License-Identifier: MIT
// The harness's way to instantiate a module of rc-emit-wasm against its own memory and function
// table, as the web shell does: returns the module's first table slot and hands back a copy of
// its rc.code section.

addToLibrary({
  rc_test_instantiate__deps: ['malloc', '$wasmTable'],
  rc_test_instantiate: function(bytes, len, helpers, tables, tablesLen) {
    const table = wasmTable;
    const m = new WebAssembly.Module(HEAPU8.slice(bytes, bytes + len));
    const sec = new Uint8Array(WebAssembly.Module.customSections(m, 'rc.code')[0]);
    const n = new DataView(sec.buffer).getUint32(24, true);
    const base = table.grow(n);
    const h = (i) => table.get(HEAPU32[(helpers >> 2) + i]);
    new WebAssembly.Instance(m, {
      rc: {dispatch: h(0), trap: h(1), cpuid: h(2), rdtsc: h(3), fpu: h(4), fstsw: h(5), point: h(6), mmx: h(7), string: h(8)},
      env: {memory: wasmMemory, table: table,
            table_base: new WebAssembly.Global({value: 'i32', mutable: false}, base)},
    });
    const p = _malloc(sec.length);
    HEAPU8.set(sec, p);
    HEAPU32[tables >> 2] = p;
    HEAPU32[tablesLen >> 2] = sec.length;
    return base;
  },
});
