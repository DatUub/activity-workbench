# Third-Party Notices

This repository combines `GPL-3.0-or-later` work by DatUub with
`GPL-3.0-only` upstream kit material by ERROR890 (from
`ScikuVRC/luna-benchmark-studio`). The combined distribution is licensed under
`GPL-3.0-only`; see `COPYRIGHT.md` and `LICENSE` for full scope and text.

This file inventories the third-party material this repository redistributes
or depends on, so that the notices those licenses require travel with the
code. It covers (1) the Rust crates in `Cargo.lock`, (2) bundled non-crate
assets, and (3) an appendix with the full standard text of every license
family occurring in the inventory.

## How to read the license expressions

Each crate lists the license expression from its own Cargo metadata,
verbatim. In SPDX expressions:

- `A OR B` — the recipient may choose either license. For permissive
  disjunctions (`MIT OR Apache-2.0` and the like) this project accepts the
  terms under the permissive alternative(s).
- `A AND B` — both licenses apply (e.g. `unicode-ident`: MIT-or-Apache-2.0
  for the code plus Unicode-3.0 for its Unicode data tables).
- `A WITH LLVM-exception` — Apache-2.0 with the LLVM exception reproduced in
  the appendix; the same crates also offer plain `Apache-2.0` and `MIT`.
- Deprecated operators `MIT/Apache-2.0` and `Apache-2.0/MIT` appear in a few
  older crates; both mean "MIT or Apache-2.0" in those crates' metadata.

Two crates reach a copyleft alternative only through a disjunction:
`self_cell 1.3.0` (`Apache-2.0 OR GPL-2.0-only`) and the `r-efi` crates
(`MIT OR Apache-2.0 OR LGPL-2.1-or-later`). This project relies on the
permissive alternatives for those crates; the GPL/LGPL texts are reproduced
in the appendix for completeness. No LGPL- or GPL-licensed code is linked
under copyleft terms. Platform-specific dependencies (Windows, macOS,
Android, WASM/wasi targets pulled in by the `iced` GUI stack) are included
in the inventory even when a given build does not compile them.

Copyright holders for the crates below are the authors named in each
crate's own `LICENSE*` files (shipped with the crate sources); the standard
texts in the appendix use placeholders where the SPDX template leaves the
holder/year open.


## Rust dependencies (Cargo.lock, 520 packages total)

Third-party crates: 513 (the remaining 7 packages in `Cargo.lock` are the
workspace crates of this repository: `activity-core`, `hw-probe`,
`parity-auditor`, and `scene-runner` under `GPL-3.0-or-later`;
`workbench-core`, `workbench-cli`, and `workbench-ui` under `GPL-3.0-only` as
combined crates embedding `config/series_*.json` — see `COPYRIGHT.md`).
Generated from `cargo +1.98.1 metadata --format-version 1 --locked` and updated
for the 6 `toml` / `winnow` crates added since via crates.io API metadata; license
expressions are reproduced verbatim from each crate's `Cargo.toml` metadata.
Repository URLs are the crate's `repository` metadata (falling back to `homepage`).

### `(MIT OR Apache-2.0) AND Unicode-3.0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| unicode-ident | 1.0.27 | [https://github.com/dtolnay/unicode-ident](https://github.com/dtolnay/unicode-ident) |

### `0BSD OR MIT OR Apache-2.0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| adler2 | 2.0.1 | [https://github.com/oyvindln/adler2](https://github.com/oyvindln/adler2) |

### `Apache-2.0` (17 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| ab_glyph | 0.2.33 | [https://github.com/alexheretic/ab-glyph](https://github.com/alexheretic/ab-glyph) |
| ab_glyph_rasterizer | 0.1.10 | [https://github.com/alexheretic/ab-glyph](https://github.com/alexheretic/ab-glyph) |
| clipboard_macos | 0.1.1 | [https://github.com/hecrj/window_clipboard](https://github.com/hecrj/window_clipboard) |
| clipboard_wayland | 0.2.2 | [https://github.com/hecrj/window_clipboard](https://github.com/hecrj/window_clipboard) |
| codespan-reporting | 0.12.0 | [https://github.com/brendanzab/codespan](https://github.com/brendanzab/codespan) |
| gethostname | 1.1.0 | [https://codeberg.org/swsnr/gethostname.rs.git](https://codeberg.org/swsnr/gethostname.rs.git) |
| gl_generator | 0.14.0 | [https://github.com/brendanzab/gl-rs/](https://github.com/brendanzab/gl-rs/) |
| glutin_wgl_sys | 0.6.1 | [https://github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| khronos_api | 3.1.0 | [https://github.com/brendanzab/gl-rs/](https://github.com/brendanzab/gl-rs/) |
| lzma-rust2 | 0.26.1 | [https://github.com/hasenbanck/lzma-rust2/](https://github.com/hasenbanck/lzma-rust2/) |
| mundy | 0.2.3 | [https://github.com/tautropfli/mundy](https://github.com/tautropfli/mundy) |
| owned_ttf_parser | 0.25.3 | [https://github.com/alexheretic/owned-ttf-parser](https://github.com/alexheretic/owned-ttf-parser) |
| sevenz-rust2 | 0.27.0 | [https://github.com/hasenbanck/sevenz-rust](https://github.com/hasenbanck/sevenz-rust) |
| spirv | 0.3.0+sdk-1.3.268.0 | [https://github.com/gfx-rs/rspirv](https://github.com/gfx-rs/rspirv) |
| unicode-linebreak | 0.1.5 | [https://github.com/axelf4/unicode-linebreak](https://github.com/axelf4/unicode-linebreak) |
| winit | 0.30.13 | [https://github.com/rust-windowing/winit](https://github.com/rust-windowing/winit) |
| zopfli | 0.8.4 | [https://github.com/zopfli-rs/zopfli](https://github.com/zopfli-rs/zopfli) |

### `Apache-2.0 AND ISC` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| ring | 0.17.14 | [https://github.com/briansmith/ring](https://github.com/briansmith/ring) |

### `Apache-2.0 AND MIT` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| dpi | 0.1.2 | [https://github.com/rust-windowing/winit](https://github.com/rust-windowing/winit) |

### `Apache-2.0 OR GPL-2.0-only` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| self_cell | 1.3.0 | [https://github.com/Voultapher/self_cell](https://github.com/Voultapher/self_cell) |

### `Apache-2.0 OR ISC OR MIT` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| rustls | 0.23.49 | [https://github.com/rustls/rustls](https://github.com/rustls/rustls) |

### `Apache-2.0 OR MIT` (45 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| async-channel | 2.5.0 | [https://github.com/smol-rs/async-channel](https://github.com/smol-rs/async-channel) |
| async-executor | 1.14.1 | [https://github.com/smol-rs/async-executor](https://github.com/smol-rs/async-executor) |
| async-fs | 2.3.0 | [https://github.com/smol-rs/async-fs](https://github.com/smol-rs/async-fs) |
| async-io | 2.6.0 | [https://github.com/smol-rs/async-io](https://github.com/smol-rs/async-io) |
| async-lock | 3.5.0 | [https://github.com/smol-rs/async-lock](https://github.com/smol-rs/async-lock) |
| async-net | 2.0.0 | [https://github.com/smol-rs/async-net](https://github.com/smol-rs/async-net) |
| async-process | 2.6.0 | [https://github.com/smol-rs/async-process](https://github.com/smol-rs/async-process) |
| async-signal | 0.2.15 | [https://github.com/smol-rs/async-signal](https://github.com/smol-rs/async-signal) |
| async-task | 4.8.0 | [https://github.com/smol-rs/async-task](https://github.com/smol-rs/async-task) |
| atomic-waker | 1.1.2 | [https://github.com/smol-rs/atomic-waker](https://github.com/smol-rs/atomic-waker) |
| autocfg | 1.5.2 | [https://github.com/cuviper/autocfg](https://github.com/cuviper/autocfg) |
| bit-set | 0.8.0 | [https://github.com/contain-rs/bit-set](https://github.com/contain-rs/bit-set) |
| bit-vec | 0.8.0 | [https://github.com/contain-rs/bit-vec](https://github.com/contain-rs/bit-vec) |
| blocking | 1.7.0 | [https://github.com/smol-rs/blocking](https://github.com/smol-rs/blocking) |
| concurrent-queue | 2.5.0 | [https://github.com/smol-rs/concurrent-queue](https://github.com/smol-rs/concurrent-queue) |
| const-oid | 0.10.3 | [https://github.com/RustCrypto/formats](https://github.com/RustCrypto/formats) |
| ctor | 0.10.1 | [https://github.com/mmastrac/rust-ctor](https://github.com/mmastrac/rust-ctor) |
| dtor | 0.8.1 | [https://github.com/mmastrac/rust-ctor](https://github.com/mmastrac/rust-ctor) |
| equivalent | 1.0.3 | [https://github.com/indexmap-rs/equivalent](https://github.com/indexmap-rs/equivalent) |
| event-listener | 5.4.2 | [https://github.com/smol-rs/event-listener](https://github.com/smol-rs/event-listener) |
| event-listener-strategy | 0.5.4 | [https://github.com/smol-rs/event-listener-strategy](https://github.com/smol-rs/event-listener-strategy) |
| fastrand | 2.5.0 | [https://github.com/smol-rs/fastrand](https://github.com/smol-rs/fastrand) |
| futures-lite | 2.7.0 | [https://github.com/smol-rs/futures-lite](https://github.com/smol-rs/futures-lite) |
| idna_adapter | 1.2.2 | [https://github.com/hsivonen/idna_adapter](https://github.com/hsivonen/idna_adapter) |
| indexmap | 2.15.0 | [https://github.com/indexmap-rs/indexmap](https://github.com/indexmap-rs/indexmap) |
| linebender_resource_handle | 0.1.1 | [https://github.com/linebender/raw_resource_handle](https://github.com/linebender/raw_resource_handle) |
| ntapi | 0.4.3 | [https://github.com/MSxDOS/ntapi](https://github.com/MSxDOS/ntapi) |
| parking | 2.2.1 | [https://github.com/smol-rs/parking](https://github.com/smol-rs/parking) |
| pin-project | 1.2.0 | [https://github.com/taiki-e/pin-project](https://github.com/taiki-e/pin-project) |
| pin-project-internal | 1.2.0 | [https://github.com/taiki-e/pin-project](https://github.com/taiki-e/pin-project) |
| pin-project-lite | 0.2.19 | [https://github.com/taiki-e/pin-project-lite](https://github.com/taiki-e/pin-project-lite) |
| polling | 3.12.0 | [https://github.com/smol-rs/polling](https://github.com/smol-rs/polling) |
| portable-atomic | 1.15.0 | [https://github.com/taiki-e/portable-atomic](https://github.com/taiki-e/portable-atomic) |
| portable-atomic-util | 0.2.8 | [https://github.com/taiki-e/portable-atomic-util](https://github.com/taiki-e/portable-atomic-util) |
| rustc-hash | 2.1.5 | [https://github.com/rust-lang/rustc-hash](https://github.com/rust-lang/rustc-hash) |
| simd_cesu8 | 1.2.1 | [https://github.com/seancroach/simd_cesu8](https://github.com/seancroach/simd_cesu8) |
| swash | 0.2.11 | [https://github.com/dfrg/swash](https://github.com/dfrg/swash) |
| utf8_iter | 1.1.0 | [https://github.com/hsivonen/utf8_iter](https://github.com/hsivonen/utf8_iter) |
| utf8parse | 0.2.2 | [https://github.com/alacritty/vte](https://github.com/alacritty/vte) |
| utf_types | 1.0.0 | [https://github.com/hsivonen/utf_types](https://github.com/hsivonen/utf_types) |
| uuid | 1.29.3 | [https://github.com/uuid-rs/uuid](https://github.com/uuid-rs/uuid) |
| yazi | 0.2.2 | [https://github.com/dfrg/yazi](https://github.com/dfrg/yazi) |
| zeno | 0.3.3 | [https://github.com/dfrg/zeno](https://github.com/dfrg/zeno) |
| zeroize | 1.9.2 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| zeroize_derive | 1.5.0 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |

### `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` (7 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| linux-raw-sys | 0.12.1 | [https://github.com/sunfishcode/linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) |
| linux-raw-sys | 0.4.15 | [https://github.com/sunfishcode/linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) |
| rustix | 0.38.44 | [https://github.com/bytecodealliance/rustix](https://github.com/bytecodealliance/rustix) |
| rustix | 1.1.6 | [https://github.com/bytecodealliance/rustix](https://github.com/bytecodealliance/rustix) |
| wasi | 0.11.1+wasi-snapshot-preview1 | [https://github.com/bytecodealliance/wasi](https://github.com/bytecodealliance/wasi) |
| wasip2 | 1.0.4+wasi-0.2.12 | [https://github.com/bytecodealliance/wasi-rs](https://github.com/bytecodealliance/wasi-rs) |
| wit-bindgen | 0.57.1 | [https://github.com/bytecodealliance/wit-bindgen](https://github.com/bytecodealliance/wit-bindgen) |

### `Apache-2.0/MIT` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| pollster | 0.4.0 | [https://github.com/zesterer/pollster](https://github.com/zesterer/pollster) |
| rustc-hash | 1.1.0 | [https://github.com/rust-lang-nursery/rustc-hash](https://github.com/rust-lang-nursery/rustc-hash) |

### `BSD-2-Clause` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| arrayref | 0.3.9 | [https://github.com/droundy/arrayref](https://github.com/droundy/arrayref) |

### `BSD-2-Clause OR Apache-2.0 OR MIT` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| zerocopy | 0.8.66 | [https://github.com/google/zerocopy](https://github.com/google/zerocopy) |
| zerocopy-derive | 0.8.66 | [https://github.com/google/zerocopy](https://github.com/google/zerocopy) |

### `BSD-3-Clause` (3 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| subtle | 2.6.1 | [https://github.com/dalek-cryptography/subtle](https://github.com/dalek-cryptography/subtle) |
| tiny-skia | 0.11.4 | [https://github.com/RazrFalcon/tiny-skia](https://github.com/RazrFalcon/tiny-skia) |
| tiny-skia-path | 0.11.4 | [https://github.com/RazrFalcon/tiny-skia/tree/master/path](https://github.com/RazrFalcon/tiny-skia/tree/master/path) |

### `BSD-3-Clause OR MIT OR Apache-2.0` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| num_enum | 0.7.6 | [https://github.com/illicitonion/num_enum](https://github.com/illicitonion/num_enum) |
| num_enum_derive | 0.7.6 | [https://github.com/illicitonion/num_enum](https://github.com/illicitonion/num_enum) |

### `BSL-1.0` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| clipboard-win | 5.5.0 | [https://github.com/DoumanAsh/clipboard-win](https://github.com/DoumanAsh/clipboard-win) |
| error-code | 3.4.0 | [https://github.com/DoumanAsh/error-code](https://github.com/DoumanAsh/error-code) |

### `CC0-1.0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| hexf-parse | 0.2.1 | [https://github.com/lifthrasiir/hexf](https://github.com/lifthrasiir/hexf) |

### `CC0-1.0 OR MIT-0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| ppmd-rust | 1.6.0 | [https://github.com/hasenbanck/ppmd-rust](https://github.com/hasenbanck/ppmd-rust) |

### `CC0-1.0 OR MIT-0 OR Apache-2.0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| constant_time_eq | 0.6.2 | [https://codeberg.org/cesarb/constant_time_eq](https://codeberg.org/cesarb/constant_time_eq) |

### `CDLA-Permissive-2.0` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| webpki-roots | 0.26.11 | [https://github.com/rustls/webpki-roots](https://github.com/rustls/webpki-roots) |
| webpki-roots | 1.0.12 | [https://github.com/rustls/webpki-roots](https://github.com/rustls/webpki-roots) |

### `ISC` (3 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| libloading | 0.8.9 | [https://github.com/nagisa/rust_libloading/](https://github.com/nagisa/rust_libloading/) |
| rustls-webpki | 0.103.17 | [https://github.com/rustls/webpki](https://github.com/rustls/webpki) |
| untrusted | 0.9.0 | [https://github.com/briansmith/untrusted](https://github.com/briansmith/untrusted) |

### `MIT` (112 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| android-build | 0.1.4 | [https://github.com/project-robius/android-build](https://github.com/project-robius/android-build) |
| ashpd | 0.11.1 | [https://github.com/bilelmoussaoui/ashpd](https://github.com/bilelmoussaoui/ashpd) |
| block | 0.1.6 | [http://github.com/SSheldon/rust-block](http://github.com/SSheldon/rust-block) |
| block2 | 0.5.1 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| block2 | 0.6.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| bytes | 1.12.2 | [https://github.com/tokio-rs/bytes](https://github.com/tokio-rs/bytes) |
| calloop | 0.13.0 | [https://github.com/Smithay/calloop](https://github.com/Smithay/calloop) |
| calloop | 0.14.5 | [https://github.com/Smithay/calloop](https://github.com/Smithay/calloop) |
| calloop-wayland-source | 0.3.0 | [https://github.com/smithay/calloop-wayland-source](https://github.com/smithay/calloop-wayland-source) |
| calloop-wayland-source | 0.4.2 | [https://github.com/smithay/calloop-wayland-source](https://github.com/smithay/calloop-wayland-source) |
| cfg_aliases | 0.2.2 | [https://github.com/katharostech/cfg_aliases](https://github.com/katharostech/cfg_aliases) |
| clipboard_x11 | 0.4.3 | [https://github.com/hecrj/window_clipboard](https://github.com/hecrj/window_clipboard) |
| core_maths | 0.1.1 | [https://github.com/robertbastian/core_maths](https://github.com/robertbastian/core_maths) |
| crunchy | 0.2.4 | [https://github.com/eira-fransham/crunchy](https://github.com/eira-fransham/crunchy) |
| dispatch | 0.2.0 | [http://github.com/SSheldon/rust-dispatch](http://github.com/SSheldon/rust-dispatch) |
| dlib | 0.5.3 | [https://github.com/elinorbgr/dlib](https://github.com/elinorbgr/dlib) |
| endi | 1.1.1 | [https://github.com/zeenix/endi](https://github.com/zeenix/endi) |
| float_next_after | 1.0.0 | [https://gitlab.com/bronsonbdevost/next_afterf](https://gitlab.com/bronsonbdevost/next_afterf) |
| fontconfig-parser | 0.5.9 | [https://github.com/Riey/fontconfig-parser](https://github.com/Riey/fontconfig-parser) |
| fontdb | 0.23.0 | [https://github.com/RazrFalcon/fontdb](https://github.com/RazrFalcon/fontdb) |
| generic-array | 0.14.7 | [https://github.com/fizyk20/generic-array.git](https://github.com/fizyk20/generic-array.git) |
| harfrust | 0.3.2 | [https://github.com/harfbuzz/harfrust](https://github.com/harfbuzz/harfrust) |
| iced | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_core | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_debug | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_futures | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_graphics | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_program | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_renderer | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_runtime | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_tiny_skia | 0.14.1 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_wgpu | 0.14.0 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_widget | 0.14.2 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| iced_winit | 0.14.1 | [https://github.com/iced-rs/iced](https://github.com/iced-rs/iced) |
| libm | 0.2.16 | [https://github.com/rust-lang/compiler-builtins](https://github.com/rust-lang/compiler-builtins) |
| libredox | 0.1.25 | [https://gitlab.redox-os.org/redox-os/libredox.git](https://gitlab.redox-os.org/redox-os/libredox.git) |
| lilt | 0.8.2 | [https://github.com/cyypherus/lilt](https://github.com/cyypherus/lilt) |
| lru | 0.16.4 | [https://github.com/jeromefroe/lru-rs.git](https://github.com/jeromefroe/lru-rs.git) |
| malloc_buf | 0.0.6 | [https://github.com/SSheldon/malloc_buf](https://github.com/SSheldon/malloc_buf) |
| memoffset | 0.9.1 | [https://github.com/Gilnaa/memoffset](https://github.com/Gilnaa/memoffset) |
| nix | 0.32.0 | [https://github.com/nix-rust/nix](https://github.com/nix-rust/nix) |
| objc | 0.2.7 | [http://github.com/SSheldon/rust-objc](http://github.com/SSheldon/rust-objc) |
| objc-sys | 0.3.5 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2 | 0.5.3 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2 | 0.6.5 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-app-kit | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-cloud-kit | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-contacts | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-data | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-image | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-location | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-encode | 4.1.0 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-foundation | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-foundation | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-link-presentation | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-metal | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-quartz-core | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-symbols | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-ui-kit | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-uniform-type-identifiers | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-user-notifications | 0.2.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| orbclient | 0.3.55 | [https://gitlab.redox-os.org/redox-os/orbclient](https://gitlab.redox-os.org/redox-os/orbclient) |
| ordered-float | 5.5.1 | [https://github.com/reem/rust-ordered-float](https://github.com/reem/rust-ordered-float) |
| quick-xml | 0.41.0 | [https://github.com/tafia/quick-xml](https://github.com/tafia/quick-xml) |
| redox_syscall | 0.4.1 | [https://gitlab.redox-os.org/redox-os/syscall](https://gitlab.redox-os.org/redox-os/syscall) |
| redox_syscall | 0.5.18 | [https://gitlab.redox-os.org/redox-os/syscall](https://gitlab.redox-os.org/redox-os/syscall) |
| redox_syscall | 0.9.5 | [https://gitlab.redox-os.org/redox-os/kernel](https://gitlab.redox-os.org/redox-os/kernel) |
| rfd | 0.15.4 | [https://github.com/PolyMeilex/rfd](https://github.com/PolyMeilex/rfd) |
| sctk-adwaita | 0.10.1 | [https://github.com/PolyMeilex/sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita) |
| simd-adler32 | 0.3.10 | [https://github.com/mcountryman/simd-adler32](https://github.com/mcountryman/simd-adler32) |
| slab | 0.4.12 | [https://github.com/tokio-rs/slab](https://github.com/tokio-rs/slab) |
| smithay-client-toolkit | 0.19.2 | [https://github.com/smithay/client-toolkit](https://github.com/smithay/client-toolkit) |
| smithay-client-toolkit | 0.20.0 | [https://github.com/smithay/client-toolkit](https://github.com/smithay/client-toolkit) |
| smithay-clipboard | 0.7.3 | [https://github.com/smithay/smithay-clipboard](https://github.com/smithay/smithay-clipboard) |
| strict-num | 0.1.1 | [https://github.com/RazrFalcon/strict-num](https://github.com/RazrFalcon/strict-num) |
| strsim | 0.11.1 | [https://github.com/rapidfuzz/strsim-rs](https://github.com/rapidfuzz/strsim-rs) |
| synstructure | 0.14.0 | [https://github.com/mystor/synstructure](https://github.com/mystor/synstructure) |
| sysinfo | 0.40.5 | [https://github.com/GuillaumeGomez/sysinfo](https://github.com/GuillaumeGomez/sysinfo) |
| tokio | 1.54.2 | [https://github.com/tokio-rs/tokio](https://github.com/tokio-rs/tokio) |
| tracing | 0.1.45 | [https://github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| tracing-attributes | 0.1.32 | [https://github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| tracing-core | 0.1.37 | [https://github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| uds_windows | 1.2.1 | [https://github.com/haraldh/rust_uds_windows](https://github.com/haraldh/rust_uds_windows) |
| urlencoding | 2.1.3 | [https://github.com/kornelski/rust_urlencoding](https://github.com/kornelski/rust_urlencoding) |
| wasmtimer | 0.4.6 | [https://github.com/whizsid/wasmtimer-rs](https://github.com/whizsid/wasmtimer-rs) |
| wayland-backend | 0.3.17 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-client | 0.31.15 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-csd-frame | 0.3.0 | [https://github.com/rust-windowing/wayland-csd-frame](https://github.com/rust-windowing/wayland-csd-frame) |
| wayland-cursor | 0.31.14 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-protocols | 0.32.13 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-protocols-experimental | 20250721.0.1 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-protocols-misc | 0.3.12 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-protocols-plasma | 0.3.12 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-protocols-wlr | 0.3.12 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-scanner | 0.31.11 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| wayland-sys | 0.31.11 | [https://github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| window_clipboard | 0.5.1 | [https://github.com/hecrj/window_clipboard](https://github.com/hecrj/window_clipboard) |
| winnow | 0.7.15 | [https://github.com/winnow-rs/winnow](https://github.com/winnow-rs/winnow) |
| winnow | 1.0.5 | [https://github.com/winnow-rs/winnow](https://github.com/winnow-rs/winnow) |
| x11-dl | 2.21.0 | [https://github.com/AltF02/x11-rs.git](https://github.com/AltF02/x11-rs.git) |
| xcursor | 0.3.12 | [https://github.com/esposm03/xcursor-rs](https://github.com/esposm03/xcursor-rs) |
| xkbcommon-dl | 0.4.2 | [https://github.com/rust-windowing/xkbcommon-dl](https://github.com/rust-windowing/xkbcommon-dl) |
| xml-rs | 0.8.29 | [https://github.com/kornelski/xml-rs](https://github.com/kornelski/xml-rs) |
| zbus | 5.19.0 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| zbus_macros | 5.19.0 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| zbus_names | 4.3.5 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| zcheapstr | 1.4.0 | [https://github.com/z-galaxy/zcheapstr/](https://github.com/z-galaxy/zcheapstr/) |
| zip | 9.10.1 | [https://github.com/zip-rs/zip2](https://github.com/zip-rs/zip2) |
| zmij | 1.0.23 | [https://github.com/dtolnay/zmij](https://github.com/dtolnay/zmij) |
| zvariant | 5.15.1 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| zvariant_derive | 5.15.1 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| zvariant_utils | 4.2.0 | [https://github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |

### `MIT OR Apache-2.0` (239 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| aes | 0.9.4 | [https://github.com/RustCrypto/block-ciphers](https://github.com/RustCrypto/block-ciphers) |
| ahash | 0.8.17 | [https://github.com/tkaitchuck/ahash](https://github.com/tkaitchuck/ahash) |
| android-activity | 0.6.2 | [https://github.com/rust-mobile/android-activity](https://github.com/rust-mobile/android-activity) |
| android_system_properties | 0.1.7 | [https://github.com/nical/android_system_properties](https://github.com/nical/android_system_properties) |
| anstream | 1.0.1 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| anstyle | 1.0.15 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| anstyle-parse | 1.0.1 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| anstyle-query | 1.1.6 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| anstyle-wincon | 3.0.12 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| arrayvec | 0.7.9 | [https://github.com/bluss/arrayvec](https://github.com/bluss/arrayvec) |
| as-raw-xcb-connection | 1.0.1 | [https://github.com/psychon/as-raw-xcb-connection](https://github.com/psychon/as-raw-xcb-connection) |
| ash | 0.38.0+1.3.281 | [https://github.com/ash-rs/ash](https://github.com/ash-rs/ash) |
| async-broadcast | 0.7.2 | [https://github.com/smol-rs/async-broadcast](https://github.com/smol-rs/async-broadcast) |
| async-recursion | 1.2.0 | [https://github.com/dcchut/async-recursion](https://github.com/dcchut/async-recursion) |
| async-trait | 0.1.92 | [https://github.com/dtolnay/async-trait](https://github.com/dtolnay/async-trait) |
| base64 | 0.22.1 | [https://github.com/marshallpierce/rust-base64](https://github.com/marshallpierce/rust-base64) |
| bitflags | 2.13.2 | [https://github.com/bitflags/bitflags](https://github.com/bitflags/bitflags) |
| block-buffer | 0.10.4 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| block-buffer | 0.12.3 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| block-padding | 0.4.2 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| bumpalo | 3.20.4 | [https://github.com/fitzgen/bumpalo](https://github.com/fitzgen/bumpalo) |
| bzip2 | 0.6.1 | [https://github.com/trifectatechfoundation/bzip2-rs](https://github.com/trifectatechfoundation/bzip2-rs) |
| cbc | 0.2.1 | [https://github.com/RustCrypto/block-modes](https://github.com/RustCrypto/block-modes) |
| cc | 1.14.0 | [https://github.com/rust-lang/cc-rs](https://github.com/rust-lang/cc-rs) |
| cfg-if | 1.0.5 | [https://github.com/rust-lang/cfg-if](https://github.com/rust-lang/cfg-if) |
| chrono | 0.4.46 | [https://github.com/chronotope/chrono](https://github.com/chronotope/chrono) |
| cipher | 0.5.2 | [https://github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| clap | 4.6.10 | [https://github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| clap_builder | 4.6.10 | [https://github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| clap_derive | 4.6.9 | [https://github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| clap_lex | 1.1.2 | [https://github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| colorchoice | 1.0.6 | [https://github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| core-foundation | 0.10.1 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| core-foundation | 0.9.4 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| core-foundation-sys | 0.8.7 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| core-graphics | 0.23.2 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| core-graphics-types | 0.1.3 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| core-graphics-types | 0.2.0 | [https://github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| cosmic-text | 0.15.0 | [https://github.com/pop-os/cosmic-text](https://github.com/pop-os/cosmic-text) |
| cpubits | 0.1.1 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| cpufeatures | 0.2.17 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| cpufeatures | 0.3.2 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| crc32fast | 1.5.6 | [https://github.com/srijs/rust-crc32fast](https://github.com/srijs/rust-crc32fast) |
| crossbeam-utils | 0.8.23 | [https://github.com/crossbeam-rs/crossbeam](https://github.com/crossbeam-rs/crossbeam) |
| crypto-common | 0.1.7 | [https://github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| crypto-common | 0.2.2 | [https://github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| digest | 0.10.7 | [https://github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| digest | 0.11.3 | [https://github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| displaydoc | 0.2.7 | [https://github.com/yaahc/displaydoc](https://github.com/yaahc/displaydoc) |
| document-features | 0.2.12 | [https://github.com/slint-ui/document-features](https://github.com/slint-ui/document-features) |
| enumflags2 | 0.7.12 | [https://github.com/meithecatte/enumflags2](https://github.com/meithecatte/enumflags2) |
| enumflags2_derive | 0.7.12 | [https://github.com/meithecatte/enumflags2](https://github.com/meithecatte/enumflags2) |
| errno | 0.3.15 | [https://github.com/lambda-fairy/rust-errno](https://github.com/lambda-fairy/rust-errno) |
| euclid | 0.22.14 | [https://github.com/servo/euclid](https://github.com/servo/euclid) |
| find-msvc-tools | 0.1.18 | [https://github.com/rust-lang/cc-rs](https://github.com/rust-lang/cc-rs) |
| flate2 | 1.1.11 | [https://github.com/rust-lang/flate2-rs](https://github.com/rust-lang/flate2-rs) |
| font-types | 0.10.1 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| font-types | 0.12.7 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| form_urlencoded | 1.2.3 | [https://github.com/servo/rust-url](https://github.com/servo/rust-url) |
| futures | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-channel | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-core | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-executor | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-io | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-macro | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-sink | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-task | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| futures-util | 0.3.34 | [https://github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| getrandom | 0.2.17 | [https://github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| getrandom | 0.3.4 | [https://github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| getrandom | 0.4.4 | [https://github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| glam | 0.25.0 | [https://github.com/bitshifter/glam-rs](https://github.com/bitshifter/glam-rs) |
| gpu-alloc | 0.6.2 | [https://github.com/zakarumych/gpu-alloc](https://github.com/zakarumych/gpu-alloc) |
| gpu-alloc-types | 0.3.1 | [https://github.com/zakarumych/gpu-alloc](https://github.com/zakarumych/gpu-alloc) |
| gpu-allocator | 0.27.0 | [https://github.com/Traverse-Research/gpu-allocator](https://github.com/Traverse-Research/gpu-allocator) |
| gpu-descriptor | 0.3.2 | [https://github.com/zakarumych/gpu-descriptor](https://github.com/zakarumych/gpu-descriptor) |
| gpu-descriptor-types | 0.2.0 | [https://github.com/zakarumych/gpu-descriptor](https://github.com/zakarumych/gpu-descriptor) |
| half | 2.7.1 | [https://github.com/VoidStarKat/half-rs](https://github.com/VoidStarKat/half-rs) |
| hashbrown | 0.15.5 | [https://github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| hashbrown | 0.16.1 | [https://github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| hashbrown | 0.17.2 | [https://github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| heck | 0.5.0 | [https://github.com/withoutboats/heck](https://github.com/withoutboats/heck) |
| hermit-abi | 0.5.3 | [https://github.com/hermit-os/hermit-rs](https://github.com/hermit-os/hermit-rs) |
| hex | 0.4.3 | [https://github.com/KokaKiwi/rust-hex](https://github.com/KokaKiwi/rust-hex) |
| hybrid-array | 0.4.16 | [https://github.com/RustCrypto/hybrid-array](https://github.com/RustCrypto/hybrid-array) |
| iana-time-zone | 0.1.65 | [https://github.com/strawlab/iana-time-zone](https://github.com/strawlab/iana-time-zone) |
| iana-time-zone-haiku | 0.1.2 | [https://github.com/strawlab/iana-time-zone](https://github.com/strawlab/iana-time-zone) |
| idna | 1.1.0 | [https://github.com/servo/rust-url/](https://github.com/servo/rust-url/) |
| inout | 0.2.6 | [https://github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| is_terminal_polyfill | 1.70.2 | [https://github.com/polyfill-rs/is_terminal_polyfill](https://github.com/polyfill-rs/is_terminal_polyfill) |
| itoa | 1.0.19 | [https://github.com/dtolnay/itoa](https://github.com/dtolnay/itoa) |
| jni | 0.22.5 | [https://github.com/jni-rs/jni-rs](https://github.com/jni-rs/jni-rs) |
| jni-macros | 0.22.5 | [https://github.com/jni-rs/jni-rs](https://github.com/jni-rs/jni-rs) |
| jni-sys | 0.3.1 | [https://github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| jni-sys | 0.4.1 | [https://github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| jni-sys-macros | 0.4.1 | [https://github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| jobserver | 0.1.36 | [https://github.com/rust-lang/jobserver-rs](https://github.com/rust-lang/jobserver-rs) |
| js-sys | 0.3.107 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys) |
| kurbo | 0.10.4 | [https://github.com/linebender/kurbo](https://github.com/linebender/kurbo) |
| libc | 0.2.191 | [https://github.com/rust-lang/libc](https://github.com/rust-lang/libc) |
| litrs | 1.1.0 | [https://github.com/LukasKalbertodt/litrs](https://github.com/LukasKalbertodt/litrs) |
| lock_api | 0.4.14 | [https://github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| log | 0.4.35 | [https://github.com/rust-lang/log](https://github.com/rust-lang/log) |
| lyon | 1.0.19 | [https://github.com/nical/lyon](https://github.com/nical/lyon) |
| lyon_algorithms | 1.0.22 | [https://github.com/nical/lyon](https://github.com/nical/lyon) |
| lyon_geom | 1.0.20 | [https://github.com/nical/lyon](https://github.com/nical/lyon) |
| lyon_path | 1.0.19 | [https://github.com/nical/lyon](https://github.com/nical/lyon) |
| lyon_tessellation | 1.0.23 | [https://github.com/nical/lyon](https://github.com/nical/lyon) |
| memmap2 | 0.9.12 | [https://github.com/RazrFalcon/memmap2-rs](https://github.com/RazrFalcon/memmap2-rs) |
| metal | 0.32.0 | [https://github.com/gfx-rs/metal-rs](https://github.com/gfx-rs/metal-rs) |
| naga | 27.0.3 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| ndk | 0.9.0 | [https://github.com/rust-mobile/ndk](https://github.com/rust-mobile/ndk) |
| ndk-context | 0.1.1 | [https://github.com/rust-windowing/android-ndk-rs](https://github.com/rust-windowing/android-ndk-rs) |
| ndk-sys | 0.6.0+11769913 | [https://github.com/rust-mobile/ndk](https://github.com/rust-mobile/ndk) |
| num-traits | 0.2.19 | [https://github.com/rust-num/num-traits](https://github.com/rust-num/num-traits) |
| once_cell | 1.21.4 | [https://github.com/matklad/once_cell](https://github.com/matklad/once_cell) |
| once_cell_polyfill | 1.70.2 | [https://github.com/polyfill-rs/once_cell_polyfill](https://github.com/polyfill-rs/once_cell_polyfill) |
| ordered-stream | 0.2.0 | [https://github.com/danieldg/ordered-stream](https://github.com/danieldg/ordered-stream) |
| parking_lot | 0.12.5 | [https://github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| parking_lot_core | 0.9.12 | [https://github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| paste | 1.0.15 | [https://github.com/dtolnay/paste](https://github.com/dtolnay/paste) |
| percent-encoding | 2.3.2 | [https://github.com/servo/rust-url/](https://github.com/servo/rust-url/) |
| piper | 0.2.5 | [https://github.com/smol-rs/piper](https://github.com/smol-rs/piper) |
| pkg-config | 0.3.34 | [https://github.com/rust-lang/pkg-config-rs](https://github.com/rust-lang/pkg-config-rs) |
| ppv-lite86 | 0.2.21 | [https://github.com/cryptocorrosion/cryptocorrosion](https://github.com/cryptocorrosion/cryptocorrosion) |
| presser | 0.3.1 | [https://github.com/EmbarkStudios/presser](https://github.com/EmbarkStudios/presser) |
| proc-macro-crate | 3.5.0 | [https://github.com/bkchr/proc-macro-crate](https://github.com/bkchr/proc-macro-crate) |
| proc-macro2 | 1.0.107 | [https://github.com/dtolnay/proc-macro2](https://github.com/dtolnay/proc-macro2) |
| profiling | 1.0.18 | [https://github.com/aclysma/profiling](https://github.com/aclysma/profiling) |
| quote | 1.0.47 | [https://github.com/dtolnay/quote](https://github.com/dtolnay/quote) |
| rand | 0.9.5 | [https://github.com/rust-random/rand](https://github.com/rust-random/rand) |
| rand_chacha | 0.9.0 | [https://github.com/rust-random/rand](https://github.com/rust-random/rand) |
| rand_core | 0.9.5 | [https://github.com/rust-random/rand](https://github.com/rust-random/rand) |
| range-alloc | 0.1.5 | [https://github.com/gfx-rs/range-alloc](https://github.com/gfx-rs/range-alloc) |
| read-fonts | 0.35.0 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| read-fonts | 0.47.0 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| regex | 1.13.2 | [https://github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| regex-automata | 0.4.19 | [https://github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| regex-syntax | 0.8.12 | [https://github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| renderdoc-sys | 1.1.0 | [https://github.com/ebkalderon/renderdoc-rs](https://github.com/ebkalderon/renderdoc-rs) |
| roxmltree | 0.21.3 | [https://github.com/RazrFalcon/roxmltree](https://github.com/RazrFalcon/roxmltree) |
| rustc_version | 0.4.1 | [https://github.com/djc/rustc-version-rs](https://github.com/djc/rustc-version-rs) |
| rustls-pki-types | 1.16.0 | [https://github.com/rustls/pki-types](https://github.com/rustls/pki-types) |
| rustversion | 1.0.23 | [https://github.com/dtolnay/rustversion](https://github.com/dtolnay/rustversion) |
| scopeguard | 1.2.0 | [https://github.com/bluss/scopeguard](https://github.com/bluss/scopeguard) |
| semver | 1.0.28 | [https://github.com/dtolnay/semver](https://github.com/dtolnay/semver) |
| serde | 1.0.230 | [https://github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| serde_core | 1.0.230 | [https://github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| serde_derive | 1.0.230 | [https://github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| serde_json | 1.0.157 | [https://github.com/serde-rs/json](https://github.com/serde-rs/json) |
| serde_repr | 0.1.21 | [https://github.com/dtolnay/serde-repr](https://github.com/dtolnay/serde-repr) |
| serde_spanned | 0.6.9 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| serde_spanned | 1.1.3 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| sha2 | 0.10.9 | [https://github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| sha2 | 0.11.3 | [https://github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| shlex | 2.0.1 | [https://github.com/comex/rust-shlex](https://github.com/comex/rust-shlex) |
| signal-hook-registry | 1.4.9 | [https://github.com/vorner/signal-hook](https://github.com/vorner/signal-hook) |
| simdutf8 | 0.1.5 | [https://github.com/rusticstuff/simdutf8](https://github.com/rusticstuff/simdutf8) |
| skrifa | 0.37.0 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| skrifa | 0.50.0 | [https://github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| smallvec | 1.16.6 | [https://github.com/smallvec/smallvec](https://github.com/smallvec/smallvec) |
| smol_str | 0.2.2 | [https://github.com/rust-analyzer/smol_str](https://github.com/rust-analyzer/smol_str) |
| softbuffer | 0.4.8 | [https://github.com/rust-windowing/softbuffer](https://github.com/rust-windowing/softbuffer) |
| stable_deref_trait | 1.2.1 | [https://github.com/storyyeller/stable_deref_trait](https://github.com/storyyeller/stable_deref_trait) |
| static_assertions | 1.1.0 | [https://github.com/nvzqz/static-assertions-rs](https://github.com/nvzqz/static-assertions-rs) |
| syn | 2.0.119 | [https://github.com/dtolnay/syn](https://github.com/dtolnay/syn) |
| syn | 3.0.10 | [https://github.com/dtolnay/syn](https://github.com/dtolnay/syn) |
| sys-locale | 0.3.2 | [https://github.com/1Password/sys-locale](https://github.com/1Password/sys-locale) |
| tempfile | 3.27.0 | [https://github.com/Stebalien/tempfile](https://github.com/Stebalien/tempfile) |
| thiserror | 1.0.69 | [https://github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| thiserror | 2.0.21 | [https://github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| thiserror-impl | 1.0.69 | [https://github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| thiserror-impl | 2.0.21 | [https://github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| toml | 0.8.23 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml | 1.2.3+spec-1.1.0 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_datetime | 0.6.11 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_datetime | 1.1.3+spec-1.1.0 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_edit | 0.22.27 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_edit | 0.25.22+spec-1.1.0 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_parser | 1.1.7+spec-1.1.0 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_write | 0.1.2 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| toml_writer | 1.2.0+spec-1.1.0 | [https://github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| ttf-parser | 0.25.1 | [https://github.com/harfbuzz/ttf-parser](https://github.com/harfbuzz/ttf-parser) |
| typed-path | 0.13.0 | [https://github.com/chipsenkbeil/typed-path](https://github.com/chipsenkbeil/typed-path) |
| typenum | 1.20.1 | [https://github.com/paholg/typenum](https://github.com/paholg/typenum) |
| unicode-bidi | 0.3.18 | [https://github.com/servo/unicode-bidi](https://github.com/servo/unicode-bidi) |
| unicode-script | 0.5.9 | [https://github.com/unicode-rs/unicode-script](https://github.com/unicode-rs/unicode-script) |
| unicode-segmentation | 1.14.0 | [https://github.com/unicode-rs/unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) |
| unicode-width | 0.2.3 | [https://github.com/unicode-rs/unicode-width](https://github.com/unicode-rs/unicode-width) |
| ureq | 2.12.1 | [https://github.com/algesten/ureq](https://github.com/algesten/ureq) |
| url | 2.5.9 | [https://github.com/servo/rust-url](https://github.com/servo/rust-url) |
| wasm-bindgen | 0.2.130 | [https://github.com/wasm-bindgen/wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen) |
| wasm-bindgen-futures | 0.4.80 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures) |
| wasm-bindgen-macro | 0.2.130 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro) |
| wasm-bindgen-macro-support | 0.2.130 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support](https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support) |
| wasm-bindgen-shared | 0.2.130 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared) |
| web-sys | 0.3.107 | [https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys) |
| web-time | 1.1.0 | [https://github.com/daxpedda/web-time](https://github.com/daxpedda/web-time) |
| wgpu | 27.0.1 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-core | 27.0.3 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-core-deps-apple | 27.0.0 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-core-deps-emscripten | 27.0.0 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-core-deps-windows-linux-android | 27.0.0 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-hal | 27.0.4 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| wgpu-types | 27.0.1 | [https://github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| windows | 0.58.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows | 0.62.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-collections | 0.3.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-core | 0.58.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-core | 0.62.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-future | 0.3.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-implement | 0.58.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-implement | 0.60.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-interface | 0.58.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-interface | 0.59.3 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-link | 0.100.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-link | 0.101.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-link | 0.2.1 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-numerics | 0.3.1 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-result | 0.2.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-result | 0.4.1 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-strings | 0.1.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-strings | 0.5.1 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-sys | 0.101.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-sys | 0.52.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-sys | 0.59.0 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-sys | 0.61.2 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-targets | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows-threading | 0.2.1 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_aarch64_gnullvm | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_aarch64_msvc | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_i686_gnu | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_i686_gnullvm | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_i686_msvc | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_x86_64_gnu | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_x86_64_gnullvm | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| windows_x86_64_msvc | 0.52.6 | [https://github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| x11rb | 0.13.2 | [https://github.com/psychon/x11rb](https://github.com/psychon/x11rb) |
| x11rb-protocol | 0.13.2 | [https://github.com/psychon/x11rb](https://github.com/psychon/x11rb) |

### `MIT OR Apache-2.0 OR LGPL-2.1-or-later` (2 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| r-efi | 5.3.0 | [https://github.com/r-efi/r-efi](https://github.com/r-efi/r-efi) |
| r-efi | 7.2.0 | [https://github.com/r-efi/r-efi](https://github.com/r-efi/r-efi) |

### `MIT OR Apache-2.0 OR Zlib` (6 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| cryoglyph | 0.1.0 | [https://github.com/iced-rs/cryoglyph](https://github.com/iced-rs/cryoglyph) |
| cursor-icon | 1.2.0 | [https://github.com/rust-windowing/cursor-icon](https://github.com/rust-windowing/cursor-icon) |
| glow | 0.16.0 | [https://github.com/grovesNL/glow](https://github.com/grovesNL/glow) |
| raw-window-handle | 0.6.2 | [https://github.com/rust-windowing/raw-window-handle](https://github.com/rust-windowing/raw-window-handle) |
| tiny-xlib | 0.2.5 | [https://github.com/rust-windowing/tiny-xlib](https://github.com/rust-windowing/tiny-xlib) |
| xkeysym | 0.2.1 | [https://github.com/notgull/xkeysym](https://github.com/notgull/xkeysym) |

### `MIT OR Zlib OR Apache-2.0` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| miniz_oxide | 0.9.1 | [https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) |

### `MIT/Apache-2.0` (16 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| bitflags | 1.3.2 | [https://github.com/bitflags/bitflags](https://github.com/bitflags/bitflags) |
| downcast-rs | 1.2.1 | [https://github.com/marcianx/downcast-rs](https://github.com/marcianx/downcast-rs) |
| etagere | 0.2.15 | [https://github.com/nical/etagere](https://github.com/nical/etagere) |
| foreign-types | 0.5.0 | [https://github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| foreign-types-macros | 0.2.4 | [https://github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| foreign-types-shared | 0.3.1 | [https://github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| guillotiere | 0.6.2 | [https://github.com/nical/guillotiere](https://github.com/nical/guillotiere) |
| khronos-egl | 6.0.0 | [https://github.com/timothee-haudebourg/khronos-egl](https://github.com/timothee-haudebourg/khronos-egl) |
| plain | 0.2.3 | [https://github.com/randomites/plain](https://github.com/randomites/plain) |
| rangemap | 1.9.0 | [https://github.com/jeffparsons/rangemap](https://github.com/jeffparsons/rangemap) |
| scoped-tls | 1.0.1 | [https://github.com/alexcrichton/scoped-tls](https://github.com/alexcrichton/scoped-tls) |
| svg_fmt | 0.4.5 | [https://github.com/nical/rust_debug](https://github.com/nical/rust_debug) |
| version_check | 0.9.5 | [https://github.com/SergioBenitez/version_check](https://github.com/SergioBenitez/version_check) |
| winapi | 0.3.9 | [https://github.com/retep998/winapi-rs](https://github.com/retep998/winapi-rs) |
| winapi-i686-pc-windows-gnu | 0.4.0 | [https://github.com/retep998/winapi-rs](https://github.com/retep998/winapi-rs) |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | [https://github.com/retep998/winapi-rs](https://github.com/retep998/winapi-rs) |

### `Unicode-3.0` (18 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| icu_collections | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_locale_core | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_normalizer | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_normalizer_data | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_properties | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_properties_data | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| icu_provider | 2.4.0 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| litemap | 0.8.3 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| potential_utf | 0.1.6 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| tinystr | 0.8.5 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| writeable | 0.6.4 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| yoke | 0.8.4 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| yoke-derive | 0.8.4 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| zerofrom | 0.1.8 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| zerofrom-derive | 0.1.8 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| zerotrie | 0.2.5 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| zerovec | 0.11.9 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| zerovec-derive | 0.11.7 | [https://github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |

### `Unlicense OR MIT` (4 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| aho-corasick | 1.1.5 | [https://github.com/BurntSushi/aho-corasick](https://github.com/BurntSushi/aho-corasick) |
| memchr | 2.8.4 | [https://github.com/BurntSushi/memchr](https://github.com/BurntSushi/memchr) |
| termcolor | 1.4.1 | [https://github.com/BurntSushi/termcolor](https://github.com/BurntSushi/termcolor) |
| winapi-util | 0.1.11 | [https://github.com/BurntSushi/winapi-util](https://github.com/BurntSushi/winapi-util) |

### `Zlib` (4 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| foldhash | 0.1.5 | [https://github.com/orlp/foldhash](https://github.com/orlp/foldhash) |
| foldhash | 0.2.0 | [https://github.com/orlp/foldhash](https://github.com/orlp/foldhash) |
| slotmap | 1.1.1 | [https://github.com/orlp/slotmap](https://github.com/orlp/slotmap) |
| zlib-rs | 0.6.10 | [https://github.com/trifectatechfoundation/zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) |

### `Zlib OR Apache-2.0 OR MIT` (15 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| bytemuck | 1.25.2 | [https://github.com/Lokathor/bytemuck](https://github.com/Lokathor/bytemuck) |
| bytemuck_derive | 1.12.1 | [https://github.com/Lokathor/bytemuck](https://github.com/Lokathor/bytemuck) |
| dispatch2 | 0.3.1 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-app-kit | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-cloud-kit | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-data | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-foundation | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-graphics | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-image | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-text | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-core-video | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-io-kit | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-io-surface | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| objc2-quartz-core | 0.3.2 | [https://github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| tinyvec | 1.13.3 | [https://github.com/Lokathor/tinyvec](https://github.com/Lokathor/tinyvec) |

### `bzip2-1.0.6` (1 crates)

| Crate | Version | Repository |
| --- | --- | --- |
| libbz2-rs-sys | 0.2.8 | [https://github.com/trifectatechfoundation/libbzip2-rs](https://github.com/trifectatechfoundation/libbzip2-rs) |

Group total check: 513 of 513 third-party crates listed above.



## Workbench typefaces

Workbench embeds the following unmodified fonts from Google Fonts. Each font
remains licensed under the **SIL Open Font License 1.1** (not sublicensed under
GPL-3.0) and ships with its own verbatim copyright notice and `OFL.txt` text in
`assets/fonts/`.

- [Urbanist](https://github.com/google/fonts/tree/main/ofl/urbanist) — Copyright 2021 The Urbanist Project Authors (https://github.com/coreyhu/Urbanist). [License](assets/fonts/urbanist/OFL.txt)
- [Questrial](https://github.com/google/fonts/tree/main/ofl/questrial) — Copyright 2011 The Questrial Project Authors (https://github.com/googlefonts/questrial). [License](assets/fonts/questrial/OFL.txt)
- [Numans](https://github.com/google/fonts/tree/main/ofl/numans) — Copyright (c) 2011, Jovanny Lemonad (http://www.jovanny.ru). [License](assets/fonts/numans/OFL.txt)

The desktop theme uses [actiVIty](https://activity.wtf/)'s dark palette and
accent colors. Workbench draws its own wave background using iced and lyon.

## Bundled non-crate assets (assets/fairbench-kit)

Everything under `assets/fairbench-kit/` that is not built from this
repository's crates is listed here, honestly split into first-party and
third-party material:

### Third-party: Intel PresentMon (`tools/PresentMon.exe`)

`assets/fairbench-kit/tools/PresentMon.exe` is Intel PresentMon 2.6.1
(console capture application). The bundled file is byte-identical to the
upstream release asset `PresentMon-2.6.1-x64.exe` SHA-256
`809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a`
(980,320 bytes) from <https://github.com/GameTechDev/PresentMon/releases/tag/v2.6.1>.

Upstream license: MIT. Copyright (C) 2017-2024 Intel Corporation. The
upstream `LICENSE.txt` text is reproduced verbatim below and also ships
with the kit at `assets/fairbench-kit/tools/PresentMon.LICENSE.txt`, next
to the bundled exe, so it travels in kit and release zips. PresentMon is
run as a separate process by the kit scripts; no part of it is linked into
the Workbench binaries.

```text
Copyright (C) 2017-2024 Intel Corporation

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom
the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL
THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES
OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE
OR OTHER DEALINGS IN THE SOFTWARE.
```

### Combined and upstream kit binaries

- `assets/fairbench-kit/activity-workbench-cli.exe` — prebuilt
  `activity-workbench-cli` (crate `crates/workbench-cli`), shipped so the
  kit runner can scrub result ZIPs without a local Rust build. Combined binary
  licensed under **`GPL-3.0-only`** (embeds `config/series_*.json`; see
  `COPYRIGHT.md`).
- `assets/fairbench-kit/tools/fairbench_director.dll` — built from
  `assets/fairbench-kit/director/src/lib.rs` (originating from ERROR890 in
  `ScikuVRC/luna-benchmark-studio`). Licensed under **`GPL-3.0-only`**.

### Upstream kit content from `ScikuVRC/luna-benchmark-studio` (`ERROR890`, `GPL-3.0-only`)

Originating from commits by **ERROR890** (`rick`) in
<https://github.com/ScikuVRC/luna-benchmark-studio> and covered by
`GPL-3.0-only` per that repository's `COPYRIGHT.md` (`7a8b35a`); modifications
in this repository are Copyright (C) 2026 DatUub (see `COPYRIGHT.md` and git
history):

- `audit_gates.ps1`, `collect_telemetry.ps1`, `run_fairbench.ps1` (modified)
- `config/series_s.json`, `config/series_x.json` (modified; embedded into `workbench-core`)
- `director/build.ps1`, `director/src/lib.rs`, `director/schema/ipc_schema.json` (modified), `director/README.md`
- `timelines/pass0_prologue_spline.json`, `timelines/pass1_save1_spline.json`, `timelines/pass2_save2_spline.json`, `timelines/pass3_city_spline.json`
- `README.md`, `.gitignore` (modified)

### First-party kit content (`DatUub`, `GPL-3.0-or-later`)

Added in this repository by DatUub under **`GPL-3.0-or-later`** (distributed
under `GPL-3.0-only` when bundled together with the ERROR890 files above):

- `scripts/pack_official.ps1`, `scripts/pc_info.ps1`
- `tests/test_families.ps1`, `tests/test_g3.ps1`
- Plus the schemas/fixtures and docs outside `assets/fairbench-kit/`.

### Game-save fixtures (`saves/`)

The `saves/` tree (`pass0_prologue`, `pass1_save1`, `pass2_save2`,
`pass3_city`) contains game-save snapshots and `settings.xml` files carried
over from `ScikuVRC/luna-benchmark-studio` (committed there by `rick`). They
are not first-party code and remain subject to the game's own terms as game
data, regardless of this repository's software license.

### Upstream alignment (actiVIty / activity-bench-kit-4)

The FairBench kit is aligned with the official `activity-bench-kit-4` /
actiVIty project (<https://activity.wtf>): the default `-Protocol official`
schedule is the upstream actiVIty fair-test schedule, and the "19 Dec 2026
Protections" (fair-test switches, log shortcut cuts, memory watchdog
behavior, shader-compile retry budget, crash-switch search, official
result-zip shape) are implemented in Rust (`crates/parity-auditor`,
`crates/workbench-core`) and `audit_gates.ps1` — see
`assets/fairbench-kit/README.md`. Console parity profiles and the 21
`larp-game` `settings.ini` aliases also align with the GPL-3.0-or-later
`mothercore-bench-pass-kit-2` fair-test profiles. Legacy unused upstream kit
scripts (`sheet.ps1`, `code_overlay.ps1`, `memguard.ps1`, `fair/shot_stats.ps1`,
`fair/cuts.json`, `fair/memory.json`, `fair/fair.ps1`) were removed in v0.11.1.

### External tools and ported runner logic

- **VIrage** (<https://github.com/VIrage-bench/VIrage>;
  `virage.dll` / `virage.exe`): the external scene/camera runner that
  `crates/scene-runner` drives across a process boundary. Upstream code is
  licensed under **`GPL-3.0-or-later`** (from v0.7.1+, PR #58, including
  pinned `v0.7.3`) and its NativeDB native-address data is licensed under
  **`CC BY 4.0`** (FSF-verified GPL-3.0 compatible). `crates/scene-runner/src/virage_native.rs`
  ports track-CSV, flight-recording, and DLL-injection runner logic from
  VIrage v0.7.3 under **`GPL-3.0-or-later`**. No VIrage binary or NativeDB
  address file is bundled or redistributed in this repo or release ZIPs;
  pinned v0.7.2 / v0.7.3 hashes live in `crates/scene-runner/src/virage072.rs`
  and `crates/workbench-core/src/flight.rs`, and Workbench downloads it
  directly from GitHub only on explicit user opt-in. Its public `PortSettings`
  format documentation is credited as the reference for `activity-core`'s
  clean-room `port_manifest` parser.
- **Microsoft Direct3D 12 Agility SDK 1.620.2** (`api.nuget.org`; Microsoft
  Software License Terms) and **SDL3 3.4.22**
  (<https://github.com/libsdl-org/SDL>; Zlib License): optional external
  third-party runtime packages fetched directly by the user on explicit opt-in
  into local `runtimes/` when preparing third-party game ports. When extracted
  into `runtimes/`, Workbench also preserves upstream `LICENSE*.txt` files
  shipped inside those archives beside the staged DLLs. Neither is linked into
  Workbench, and neither is bundled or redistributed by this repository.
- **amd-smi / nvidia-smi**: system-vendor tools the telemetry sampler calls
  when present on the host. Not redistributed here.
- **Intel PresentMon ETW provider / Windows performance counters**: part of
  the host platform, not redistributed here (only the PresentMon console
  capture exe above is bundled).

### Provenance to verify

- The exact capture provenance of the `saves/` snapshots (which account /
  build produced each snapshot) is recorded operationally in the kit
  README's pass descriptions but no per-file authorship manifest is
  committed. If you redistribute modified save fixtures, re-verify their
  provenance first.
- No other vendored third-party content was found under `saves/`,
  `scripts/`, `tools/`, or `director/` beyond the items above.

## Appendix: standard license texts

One full standard text per license family occurring in the inventory above.
Deprecated-expression spellings (`MIT/Apache-2.0`) map to the MIT and
Apache-2.0 texts below. No MPL-2.0 (or other) family occurs in the current
`Cargo.lock` inventory; if a future dependency adds one, its text belongs
here.


### MIT License

SPDX License List (github.com/spdx/license-list-data, text/MIT.txt).

```text
MIT License

Copyright (c) <year> <copyright holders>

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the
following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial
portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT
LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO
EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
USE OR OTHER DEALINGS IN THE SOFTWARE.
```

### Apache License 2.0

SPDX License List (text/Apache-2.0.txt).

```text
Apache License
Version 2.0, January 2004
http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.

"License" shall mean the terms and conditions for use, reproduction, and distribution as defined by Sections 1 through 9 of this document.

"Licensor" shall mean the copyright owner or entity authorized by the copyright owner that is granting the License.

"Legal Entity" shall mean the union of the acting entity and all other entities that control, are controlled by, or are under common control with that entity. For the purposes of this definition, "control" means (i) the power, direct or indirect, to cause the direction or management of such entity, whether by contract or otherwise, or (ii) ownership of fifty percent (50%) or more of the outstanding shares, or (iii) beneficial ownership of such entity.

"You" (or "Your") shall mean an individual or Legal Entity exercising permissions granted by this License.

"Source" form shall mean the preferred form for making modifications, including but not limited to software source code, documentation source, and configuration files.

"Object" form shall mean any form resulting from mechanical transformation or translation of a Source form, including but not limited to compiled object code, generated documentation, and conversions to other media types.

"Work" shall mean the work of authorship, whether in Source or Object form, made available under the License, as indicated by a copyright notice that is included in or attached to the work (an example is provided in the Appendix below).

"Derivative Works" shall mean any work, whether in Source or Object form, that is based on (or derived from) the Work and for which the editorial revisions, annotations, elaborations, or other modifications represent, as a whole, an original work of authorship. For the purposes of this License, Derivative Works shall not include works that remain separable from, or merely link (or bind by name) to the interfaces of, the Work and Derivative Works thereof.

"Contribution" shall mean any work of authorship, including the original version of the Work and any modifications or additions to that Work or Derivative Works thereof, that is intentionally submitted to Licensor for inclusion in the Work by the copyright owner or by an individual or Legal Entity authorized to submit on behalf of the copyright owner. For the purposes of this definition, "submitted" means any form of electronic, verbal, or written communication sent to the Licensor or its representatives, including but not limited to communication on electronic mailing lists, source code control systems, and issue tracking systems that are managed by, or on behalf of, the Licensor for the purpose of discussing and improving the Work, but excluding communication that is conspicuously marked or otherwise designated in writing by the copyright owner as "Not a Contribution."

"Contributor" shall mean Licensor and any individual or Legal Entity on behalf of whom a Contribution has been received by Licensor and subsequently incorporated within the Work.

2. Grant of Copyright License. Subject to the terms and conditions of this License, each Contributor hereby grants to You a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable copyright license to reproduce, prepare Derivative Works of, publicly display, publicly perform, sublicense, and distribute the Work and such Derivative Works in Source or Object form.

3. Grant of Patent License. Subject to the terms and conditions of this License, each Contributor hereby grants to You a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable (except as stated in this section) patent license to make, have made, use, offer to sell, sell, import, and otherwise transfer the Work, where such license applies only to those patent claims licensable by such Contributor that are necessarily infringed by their Contribution(s) alone or by combination of their Contribution(s) with the Work to which such Contribution(s) was submitted. If You institute patent litigation against any entity (including a cross-claim or counterclaim in a lawsuit) alleging that the Work or a Contribution incorporated within the Work constitutes direct or contributory patent infringement, then any patent licenses granted to You under this License for that Work shall terminate as of the date such litigation is filed.

4. Redistribution. You may reproduce and distribute copies of the Work or Derivative Works thereof in any medium, with or without modifications, and in Source or Object form, provided that You meet the following conditions:

     (a) You must give any other recipients of the Work or Derivative Works a copy of this License; and

     (b) You must cause any modified files to carry prominent notices stating that You changed the files; and

     (c) You must retain, in the Source form of any Derivative Works that You distribute, all copyright, patent, trademark, and attribution notices from the Source form of the Work, excluding those notices that do not pertain to any part of the Derivative Works; and

     (d) If the Work includes a "NOTICE" text file as part of its distribution, then any Derivative Works that You distribute must include a readable copy of the attribution notices contained within such NOTICE file, excluding those notices that do not pertain to any part of the Derivative Works, in at least one of the following places: within a NOTICE text file distributed as part of the Derivative Works; within the Source form or documentation, if provided along with the Derivative Works; or, within a display generated by the Derivative Works, if and wherever such third-party notices normally appear. The contents of the NOTICE file are for informational purposes only and do not modify the License. You may add Your own attribution notices within Derivative Works that You distribute, alongside or as an addendum to the NOTICE text from the Work, provided that such additional attribution notices cannot be construed as modifying the License.

     You may add Your own copyright statement to Your modifications and may provide additional or different license terms and conditions for use, reproduction, or distribution of Your modifications, or for any such Derivative Works as a whole, provided Your use, reproduction, and distribution of the Work otherwise complies with the conditions stated in this License.

5. Submission of Contributions. Unless You explicitly state otherwise, any Contribution intentionally submitted for inclusion in the Work by You to the Licensor shall be under the terms and conditions of this License, without any additional terms or conditions. Notwithstanding the above, nothing herein shall supersede or modify the terms of any separate license agreement you may have executed with Licensor regarding such Contributions.

6. Trademarks. This License does not grant permission to use the trade names, trademarks, service marks, or product names of the Licensor, except as required for reasonable and customary use in describing the origin of the Work and reproducing the content of the NOTICE file.

7. Disclaimer of Warranty. Unless required by applicable law or agreed to in writing, Licensor provides the Work (and each Contributor provides its Contributions) on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied, including, without limitation, any warranties or conditions of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A PARTICULAR PURPOSE. You are solely responsible for determining the appropriateness of using or redistributing the Work and assume any risks associated with Your exercise of permissions under this License.

8. Limitation of Liability. In no event and under no legal theory, whether in tort (including negligence), contract, or otherwise, unless required by applicable law (such as deliberate and grossly negligent acts) or agreed to in writing, shall any Contributor be liable to You for damages, including any direct, indirect, special, incidental, or consequential damages of any character arising as a result of this License or out of the use or inability to use the Work (including but not limited to damages for loss of goodwill, work stoppage, computer failure or malfunction, or any and all other commercial damages or losses), even if such Contributor has been advised of the possibility of such damages.

9. Accepting Warranty or Additional Liability. While redistributing the Work or Derivative Works thereof, You may choose to offer, and charge a fee for, acceptance of support, warranty, indemnity, or other liability obligations and/or rights consistent with this License. However, in accepting such obligations, You may act only on Your own behalf and on Your sole responsibility, not on behalf of any other Contributor, and only if You agree to indemnify, defend, and hold each Contributor harmless for any liability incurred by, or claims asserted against, such Contributor by reason of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS

APPENDIX: How to apply the Apache License to your work.

To apply the Apache License to your work, attach the following boilerplate notice, with the fields enclosed by brackets "[]" replaced with your own identifying information. (Don't include the brackets!)  The text should be enclosed in the appropriate comment syntax for the file format. We also recommend that a file or class name and description of purpose be included on the same "printed page" as the copyright notice for easier identification within third-party archives.

Copyright [yyyy] [name of copyright owner]

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

### BSD 2-Clause ("Simplified") License

SPDX License List (text/BSD-2-Clause.txt); `<year> <owner>` placeholders are filled from each crate's own LICENSE file.

```text
Copyright (c) <year> <owner> 

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### BSD 3-Clause ("Revised") License

SPDX License List (text/BSD-3-Clause.txt); `<year> <owner>` placeholders are filled from each crate's own LICENSE file.

```text
Copyright (c) <year> <owner>. 

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### ISC License

SPDX License List (text/ISC.txt).

```text
ISC License

Copyright <year> <owner> 

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

### Unicode License v3 (Unicode-3.0)

SPDX License List (text/Unicode-3.0.txt).

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### Zlib License

SPDX License List (text/Zlib.txt).

```text
zlib License

This software is provided 'as-is', without any express or implied warranty.  In no event will the authors be held liable for any damages arising from the use of this software.

Permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the following restrictions:

     1. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required.

     2. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original software.

     3. This notice may not be removed or altered from any source distribution.
```

### The Unlicense

SPDX License List (text/Unlicense.txt).

```text
This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or distribute this software, either in source code form or as a compiled binary, for any purpose, commercial or non-commercial, and by any means.

In jurisdictions that recognize copyright laws, the author or authors of this software dedicate any and all copyright interest in the software to the public domain. We make this dedication for the benefit of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of relinquishment in perpetuity of all present and future rights to this software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <http://unlicense.org/>
```

### BSD Zero Clause License (0BSD)

SPDX License List (text/0BSD.txt).

```text
Copyright (C) YEAR by AUTHOR EMAIL

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

### Boost Software License 1.0 (BSL-1.0)

SPDX License List (text/BSL-1.0.txt).

```text
Boost Software License - Version 1.0 - August 17th, 2003

Permission is hereby granted, free of charge, to any person or organization obtaining a copy of the software and accompanying documentation covered by this license (the "Software") to use, reproduce, display, distribute, execute, and transmit the Software, and to prepare derivative works of the Software, and to permit third-parties to whom the Software is furnished to do so, all subject to the following:

The copyright notices in the Software and this entire statement, including the above license grant, this restriction and the following disclaimer, must be included in all copies of the Software, in whole or in part, and all derivative works of the Software, unless such copies or derivative works are solely in the form of machine-executable object code generated by a source language processor.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE, TITLE AND NON-INFRINGEMENT. IN NO EVENT SHALL THE COPYRIGHT HOLDERS OR ANYONE DISTRIBUTING THE SOFTWARE BE LIABLE FOR ANY DAMAGES OR OTHER LIABILITY, WHETHER IN CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

### Community Data License Agreement — Permissive 2.0 (CDLA-Permissive-2.0)

SPDX License List (text/CDLA-Permissive-2.0.txt).

```text
Community Data License Agreement - Permissive - Version 2.0

This is the Community Data License Agreement - Permissive, Version 2.0 (the "agreement"). Data Provider(s) and Data Recipient(s) agree as follows:

1. Provision of the Data

1.1. A Data Recipient may use, modify, and share the Data made available by Data Provider(s) under this agreement if that Data Recipient follows the terms of this agreement.

1.2. This agreement does not impose any restriction on a Data Recipient's use, modification, or sharing of any portions of the Data that are in the public domain or that may be used, modified, or shared under any other legal exception or limitation.

2. Conditions for Sharing Data

2.1. A Data Recipient may share Data, with or without modifications, so long as the Data Recipient makes available the text of this agreement with the shared Data.

3. No Restrictions on Results

3.1. This agreement does not impose any restriction or obligations with respect to the use, modification, or sharing of Results.

4. No Warranty; Limitation of Liability

4.1. All Data Recipients receive the Data subject to the following terms:

THE DATA IS PROVIDED ON AN "AS IS" BASIS, WITHOUT REPRESENTATIONS, WARRANTIES OR CONDITIONS OF ANY KIND, EITHER EXPRESS OR IMPLIED INCLUDING, WITHOUT LIMITATION, ANY WARRANTIES OR CONDITIONS OF TITLE, NON-INFRINGEMENT, MERCHANTABILITY OR FITNESS FOR A PARTICULAR PURPOSE.

NO DATA PROVIDER SHALL HAVE ANY LIABILITY FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING WITHOUT LIMITATION LOST PROFITS), HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE DATA OR RESULTS, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.

5. Definitions

5.1. "Data" means the material received by a Data Recipient under this agreement.

5.2. "Data Provider" means any person who is the source of Data provided under this agreement and in reliance on a Data Recipient's agreement to its terms.

5.3. "Data Recipient" means any person who receives Data directly or indirectly from a Data Provider and agrees to the terms of this agreement.

5.4. "Results" means any outcome obtained by computational analysis of Data, including for example machine learning models and models' insights.
```

### Creative Commons CC0 1.0 Universal (CC0-1.0)

SPDX License List (text/CC0-1.0.txt).

```text
Creative Commons Legal Code

CC0 1.0 Universal

    CREATIVE COMMONS CORPORATION IS NOT A LAW FIRM AND DOES NOT PROVIDE
    LEGAL SERVICES. DISTRIBUTION OF THIS DOCUMENT DOES NOT CREATE AN
    ATTORNEY-CLIENT RELATIONSHIP. CREATIVE COMMONS PROVIDES THIS
    INFORMATION ON AN "AS-IS" BASIS. CREATIVE COMMONS MAKES NO WARRANTIES
    REGARDING THE USE OF THIS DOCUMENT OR THE INFORMATION OR WORKS
    PROVIDED HEREUNDER, AND DISCLAIMS LIABILITY FOR DAMAGES RESULTING FROM
    THE USE OF THIS DOCUMENT OR THE INFORMATION OR WORKS PROVIDED
    HEREUNDER.

Statement of Purpose

The laws of most jurisdictions throughout the world automatically confer
exclusive Copyright and Related Rights (defined below) upon the creator
and subsequent owner(s) (each and all, an "owner") of an original work of
authorship and/or a database (each, a "Work").

Certain owners wish to permanently relinquish those rights to a Work for
the purpose of contributing to a commons of creative, cultural and
scientific works ("Commons") that the public can reliably and without fear
of later claims of infringement build upon, modify, incorporate in other
works, reuse and redistribute as freely as possible in any form whatsoever
and for any purposes, including without limitation commercial purposes.
These owners may contribute to the Commons to promote the ideal of a free
culture and the further production of creative, cultural and scientific
works, or to gain reputation or greater distribution for their Work in
part through the use and efforts of others.

For these and/or other purposes and motivations, and without any
expectation of additional consideration or compensation, the person
associating CC0 with a Work (the "Affirmer"), to the extent that he or she
is an owner of Copyright and Related Rights in the Work, voluntarily
elects to apply CC0 to the Work and publicly distribute the Work under its
terms, with knowledge of his or her Copyright and Related Rights in the
Work and the meaning and intended legal effect of CC0 on those rights.

1. Copyright and Related Rights. A Work made available under CC0 may be
protected by copyright and related or neighboring rights ("Copyright and
Related Rights"). Copyright and Related Rights include, but are not
limited to, the following:

  i. the right to reproduce, adapt, distribute, perform, display,
     communicate, and translate a Work;
 ii. moral rights retained by the original author(s) and/or performer(s);
iii. publicity and privacy rights pertaining to a person's image or
     likeness depicted in a Work;
 iv. rights protecting against unfair competition in regards to a Work,
     subject to the limitations in paragraph 4(a), below;
  v. rights protecting the extraction, dissemination, use and reuse of data
     in a Work;
 vi. database rights (such as those arising under Directive 96/9/EC of the
     European Parliament and of the Council of 11 March 1996 on the legal
     protection of databases, and under any national implementation
     thereof, including any amended or successor version of such
     directive); and
vii. other similar, equivalent or corresponding rights throughout the
     world based on applicable law or treaty, and any national
     implementations thereof.

2. Waiver. To the greatest extent permitted by, but not in contravention
of, applicable law, Affirmer hereby overtly, fully, permanently,
irrevocably and unconditionally waives, abandons, and surrenders all of
Affirmer's Copyright and Related Rights and associated claims and causes
of action, whether now known or unknown (including existing as well as
future claims and causes of action), in the Work (i) in all territories
worldwide, (ii) for the maximum duration provided by applicable law or
treaty (including future time extensions), (iii) in any current or future
medium and for any number of copies, and (iv) for any purpose whatsoever,
including without limitation commercial, advertising or promotional
purposes (the "Waiver"). Affirmer makes the Waiver for the benefit of each
member of the public at large and to the detriment of Affirmer's heirs and
successors, fully intending that such Waiver shall not be subject to
revocation, rescission, cancellation, termination, or any other legal or
equitable action to disrupt the quiet enjoyment of the Work by the public
as contemplated by Affirmer's express Statement of Purpose.

3. Public License Fallback. Should any part of the Waiver for any reason
be judged legally invalid or ineffective under applicable law, then the
Waiver shall be preserved to the maximum extent permitted taking into
account Affirmer's express Statement of Purpose. In addition, to the
extent the Waiver is so judged Affirmer hereby grants to each affected
person a royalty-free, non transferable, non sublicensable, non exclusive,
irrevocable and unconditional license to exercise Affirmer's Copyright and
Related Rights in the Work (i) in all territories worldwide, (ii) for the
maximum duration provided by applicable law or treaty (including future
time extensions), (iii) in any current or future medium and for any number
of copies, and (iv) for any purpose whatsoever, including without
limitation commercial, advertising or promotional purposes (the
"License"). The License shall be deemed effective as of the date CC0 was
applied by Affirmer to the Work. Should any part of the License for any
reason be judged legally invalid or ineffective under applicable law, such
partial invalidity or ineffectiveness shall not invalidate the remainder
of the License, and in such case Affirmer hereby affirms that he or she
will not (i) exercise any of his or her remaining Copyright and Related
Rights in the Work or (ii) assert any associated claims and causes of
action with respect to the Work, in either case contrary to Affirmer's
express Statement of Purpose.

4. Limitations and Disclaimers.

 a. No trademark or patent rights held by Affirmer are waived, abandoned,
    surrendered, licensed or otherwise affected by this document.
 b. Affirmer offers the Work as-is and makes no representations or
    warranties of any kind concerning the Work, express, implied,
    statutory or otherwise, including without limitation warranties of
    title, merchantability, fitness for a particular purpose, non
    infringement, or the absence of latent or other defects, accuracy, or
    the present or absence of errors, whether or not discoverable, all to
    the greatest extent permissible under applicable law.
 c. Affirmer disclaims responsibility for clearing rights of other persons
    that may apply to the Work or any use thereof, including without
    limitation any person's Copyright and Related Rights in the Work.
    Further, Affirmer disclaims responsibility for obtaining any necessary
    consents, permissions or other rights required for any use of the
    Work.
 d. Affirmer understands and acknowledges that Creative Commons is not a
    party to this document and has no duty or obligation with respect to
    this CC0 or use of the Work.
```

### MIT No Attribution (MIT-0)

SPDX License List (text/MIT-0.txt).

```text
MIT No Attribution

Copyright <YEAR> <COPYRIGHT HOLDER>

Permission is hereby granted, free of charge, to any person obtaining a copy of this
software and associated documentation files (the "Software"), to deal in the Software
without restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT
HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

### bzip2 / libbzip2 License 1.0.6

SPDX License List (text/bzip2-1.0.6.txt).

```text
This program, "bzip2", the associated library "libbzip2", and all documentation, are copyright (C) 1996-2010 Julian R Seward. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

     1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

     2. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required.

     3. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original software.

     4. The name of the author may not be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Julian Seward, jseward@bzip.org bzip2/libbzip2 version 1.0.6 of 6 September 2010
```

### GNU General Public License v2.0 only (GPL-2.0-only)

GNU Project (https://www.gnu.org/licenses/old-licenses/gpl-2.0.txt). Reached only via disjunctions (see inventory: `self_cell`), where the Apache-2.0 alternative can be chosen instead.

```text
                    GNU GENERAL PUBLIC LICENSE
                       Version 2, June 1991

 Copyright (C) 1989, 1991 Free Software Foundation, Inc.,
 <https://fsf.org/>
 Everyone is permitted to copy and distribute verbatim copies
 of this license document, but changing it is not allowed.

                            Preamble

  The licenses for most software are designed to take away your
freedom to share and change it.  By contrast, the GNU General Public
License is intended to guarantee your freedom to share and change free
software--to make sure the software is free for all its users.  This
General Public License applies to most of the Free Software
Foundation's software and to any other program whose authors commit to
using it.  (Some other Free Software Foundation software is covered by
the GNU Lesser General Public License instead.)  You can apply it to
your programs, too.

  When we speak of free software, we are referring to freedom, not
price.  Our General Public Licenses are designed to make sure that you
have the freedom to distribute copies of free software (and charge for
this service if you wish), that you receive source code or can get it
if you want it, that you can change the software or use pieces of it
in new free programs; and that you know you can do these things.

  To protect your rights, we need to make restrictions that forbid
anyone to deny you these rights or to ask you to surrender the rights.
These restrictions translate to certain responsibilities for you if you
distribute copies of the software, or if you modify it.

  For example, if you distribute copies of such a program, whether
gratis or for a fee, you must give the recipients all the rights that
you have.  You must make sure that they, too, receive or can get the
source code.  And you must show them these terms so they know their
rights.

  We protect your rights with two steps: (1) copyright the software, and
(2) offer you this license which gives you legal permission to copy,
distribute and/or modify the software.

  Also, for each author's protection and ours, we want to make certain
that everyone understands that there is no warranty for this free
software.  If the software is modified by someone else and passed on, we
want its recipients to know that what they have is not the original, so
that any problems introduced by others will not reflect on the original
authors' reputations.

  Finally, any free program is threatened constantly by software
patents.  We wish to avoid the danger that redistributors of a free
program will individually obtain patent licenses, in effect making the
program proprietary.  To prevent this, we have made it clear that any
patent must be licensed for everyone's free use or not licensed at all.

  The precise terms and conditions for copying, distribution and
modification follow.

                    GNU GENERAL PUBLIC LICENSE
   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

  0. This License applies to any program or other work which contains
a notice placed by the copyright holder saying it may be distributed
under the terms of this General Public License.  The "Program", below,
refers to any such program or work, and a "work based on the Program"
means either the Program or any derivative work under copyright law:
that is to say, a work containing the Program or a portion of it,
either verbatim or with modifications and/or translated into another
language.  (Hereinafter, translation is included without limitation in
the term "modification".)  Each licensee is addressed as "you".

Activities other than copying, distribution and modification are not
covered by this License; they are outside its scope.  The act of
running the Program is not restricted, and the output from the Program
is covered only if its contents constitute a work based on the
Program (independent of having been made by running the Program).
Whether that is true depends on what the Program does.

  1. You may copy and distribute verbatim copies of the Program's
source code as you receive it, in any medium, provided that you
conspicuously and appropriately publish on each copy an appropriate
copyright notice and disclaimer of warranty; keep intact all the
notices that refer to this License and to the absence of any warranty;
and give any other recipients of the Program a copy of this License
along with the Program.

You may charge a fee for the physical act of transferring a copy, and
you may at your option offer warranty protection in exchange for a fee.

  2. You may modify your copy or copies of the Program or any portion
of it, thus forming a work based on the Program, and copy and
distribute such modifications or work under the terms of Section 1
above, provided that you also meet all of these conditions:

    a) You must cause the modified files to carry prominent notices
    stating that you changed the files and the date of any change.

    b) You must cause any work that you distribute or publish, that in
    whole or in part contains or is derived from the Program or any
    part thereof, to be licensed as a whole at no charge to all third
    parties under the terms of this License.

    c) If the modified program normally reads commands interactively
    when run, you must cause it, when started running for such
    interactive use in the most ordinary way, to print or display an
    announcement including an appropriate copyright notice and a
    notice that there is no warranty (or else, saying that you provide
    a warranty) and that users may redistribute the program under
    these conditions, and telling the user how to view a copy of this
    License.  (Exception: if the Program itself is interactive but
    does not normally print such an announcement, your work based on
    the Program is not required to print an announcement.)

These requirements apply to the modified work as a whole.  If
identifiable sections of that work are not derived from the Program,
and can be reasonably considered independent and separate works in
themselves, then this License, and its terms, do not apply to those
sections when you distribute them as separate works.  But when you
distribute the same sections as part of a whole which is a work based
on the Program, the distribution of the whole must be on the terms of
this License, whose permissions for other licensees extend to the
entire whole, and thus to each and every part regardless of who wrote it.

Thus, it is not the intent of this section to claim rights or contest
your rights to work written entirely by you; rather, the intent is to
exercise the right to control the distribution of derivative or
collective works based on the Program.

In addition, mere aggregation of another work not based on the Program
with the Program (or with a work based on the Program) on a volume of
a storage or distribution medium does not bring the other work under
the scope of this License.

  3. You may copy and distribute the Program (or a work based on it,
under Section 2) in object code or executable form under the terms of
Sections 1 and 2 above provided that you also do one of the following:

    a) Accompany it with the complete corresponding machine-readable
    source code, which must be distributed under the terms of Sections
    1 and 2 above on a medium customarily used for software interchange; or,

    b) Accompany it with a written offer, valid for at least three
    years, to give any third party, for a charge no more than your
    cost of physically performing source distribution, a complete
    machine-readable copy of the corresponding source code, to be
    distributed under the terms of Sections 1 and 2 above on a medium
    customarily used for software interchange; or,

    c) Accompany it with the information you received as to the offer
    to distribute corresponding source code.  (This alternative is
    allowed only for noncommercial distribution and only if you
    received the program in object code or executable form with such
    an offer, in accord with Subsection b above.)

The source code for a work means the preferred form of the work for
making modifications to it.  For an executable work, complete source
code means all the source code for all modules it contains, plus any
associated interface definition files, plus the scripts used to
control compilation and installation of the executable.  However, as a
special exception, the source code distributed need not include
anything that is normally distributed (in either source or binary
form) with the major components (compiler, kernel, and so on) of the
operating system on which the executable runs, unless that component
itself accompanies the executable.

If distribution of executable or object code is made by offering
access to copy from a designated place, then offering equivalent
access to copy the source code from the same place counts as
distribution of the source code, even though third parties are not
compelled to copy the source along with the object code.

  4. You may not copy, modify, sublicense, or distribute the Program
except as expressly provided under this License.  Any attempt
otherwise to copy, modify, sublicense or distribute the Program is
void, and will automatically terminate your rights under this License.
However, parties who have received copies, or rights, from you under
this License will not have their licenses terminated so long as such
parties remain in full compliance.

  5. You are not required to accept this License, since you have not
signed it.  However, nothing else grants you permission to modify or
distribute the Program or its derivative works.  These actions are
prohibited by law if you do not accept this License.  Therefore, by
modifying or distributing the Program (or any work based on the
Program), you indicate your acceptance of this License to do so, and
all its terms and conditions for copying, distributing or modifying
the Program or works based on it.

  6. Each time you redistribute the Program (or any work based on the
Program), the recipient automatically receives a license from the
original licensor to copy, distribute or modify the Program subject to
these terms and conditions.  You may not impose any further
restrictions on the recipients' exercise of the rights granted herein.
You are not responsible for enforcing compliance by third parties to
this License.

  7. If, as a consequence of a court judgment or allegation of patent
infringement or for any other reason (not limited to patent issues),
conditions are imposed on you (whether by court order, agreement or
otherwise) that contradict the conditions of this License, they do not
excuse you from the conditions of this License.  If you cannot
distribute so as to satisfy simultaneously your obligations under this
License and any other pertinent obligations, then as a consequence you
may not distribute the Program at all.  For example, if a patent
license would not permit royalty-free redistribution of the Program by
all those who receive copies directly or indirectly through you, then
the only way you could satisfy both it and this License would be to
refrain entirely from distribution of the Program.

If any portion of this section is held invalid or unenforceable under
any particular circumstance, the balance of the section is intended to
apply and the section as a whole is intended to apply in other
circumstances.

It is not the purpose of this section to induce you to infringe any
patents or other property right claims or to contest validity of any
such claims; this section has the sole purpose of protecting the
integrity of the free software distribution system, which is
implemented by public license practices.  Many people have made
generous contributions to the wide range of software distributed
through that system in reliance on consistent application of that
system; it is up to the author/donor to decide if he or she is willing
to distribute software through any other system and a licensee cannot
impose that choice.

This section is intended to make thoroughly clear what is believed to
be a consequence of the rest of this License.

  8. If the distribution and/or use of the Program is restricted in
certain countries either by patents or by copyrighted interfaces, the
original copyright holder who places the Program under this License
may add an explicit geographical distribution limitation excluding
those countries, so that distribution is permitted only in or among
countries not thus excluded.  In such case, this License incorporates
the limitation as if written in the body of this License.

  9. The Free Software Foundation may publish revised and/or new versions
of the General Public License from time to time.  Such new versions will
be similar in spirit to the present version, but may differ in detail to
address new problems or concerns.

Each version is given a distinguishing version number.  If the Program
specifies a version number of this License which applies to it and "any
later version", you have the option of following the terms and conditions
either of that version or of any later version published by the Free
Software Foundation.  If the Program does not specify a version number of
this License, you may choose any version ever published by the Free Software
Foundation.

  10. If you wish to incorporate parts of the Program into other free
programs whose distribution conditions are different, write to the author
to ask for permission.  For software which is copyrighted by the Free
Software Foundation, write to the Free Software Foundation; we sometimes
make exceptions for this.  Our decision will be guided by the two goals
of preserving the free status of all derivatives of our free software and
of promoting the sharing and reuse of software generally.

                            NO WARRANTY

  11. BECAUSE THE PROGRAM IS LICENSED FREE OF CHARGE, THERE IS NO WARRANTY
FOR THE PROGRAM, TO THE EXTENT PERMITTED BY APPLICABLE LAW.  EXCEPT WHEN
OTHERWISE STATED IN WRITING THE COPYRIGHT HOLDERS AND/OR OTHER PARTIES
PROVIDE THE PROGRAM "AS IS" WITHOUT WARRANTY OF ANY KIND, EITHER EXPRESSED
OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE.  THE ENTIRE RISK AS
TO THE QUALITY AND PERFORMANCE OF THE PROGRAM IS WITH YOU.  SHOULD THE
PROGRAM PROVE DEFECTIVE, YOU ASSUME THE COST OF ALL NECESSARY SERVICING,
REPAIR OR CORRECTION.

  12. IN NO EVENT UNLESS REQUIRED BY APPLICABLE LAW OR AGREED TO IN WRITING
WILL ANY COPYRIGHT HOLDER, OR ANY OTHER PARTY WHO MAY MODIFY AND/OR
REDISTRIBUTE THE PROGRAM AS PERMITTED ABOVE, BE LIABLE TO YOU FOR DAMAGES,
INCLUDING ANY GENERAL, SPECIAL, INCIDENTAL OR CONSEQUENTIAL DAMAGES ARISING
OUT OF THE USE OR INABILITY TO USE THE PROGRAM (INCLUDING BUT NOT LIMITED
TO LOSS OF DATA OR DATA BEING RENDERED INACCURATE OR LOSSES SUSTAINED BY
YOU OR THIRD PARTIES OR A FAILURE OF THE PROGRAM TO OPERATE WITH ANY OTHER
PROGRAMS), EVEN IF SUCH HOLDER OR OTHER PARTY HAS BEEN ADVISED OF THE
POSSIBILITY OF SUCH DAMAGES.

                     END OF TERMS AND CONDITIONS

            How to Apply These Terms to Your New Programs

  If you develop a new program, and you want it to be of the greatest
possible use to the public, the best way to achieve this is to make it
free software which everyone can redistribute and change under these terms.

  To do so, attach the following notices to the program.  It is safest
to attach them to the start of each source file to most effectively
convey the exclusion of warranty; and each file should have at least
the "copyright" line and a pointer to where the full notice is found.

    <one line to give the program's name and a brief idea of what it does.>
    Copyright (C) <year>  <name of author>

    This program is free software; you can redistribute it and/or modify
    it under the terms of the GNU General Public License as published by
    the Free Software Foundation; either version 2 of the License, or
    (at your option) any later version.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License along
    with this program; if not, see <https://www.gnu.org/licenses/>.

Also add information on how to contact you by electronic and paper mail.

If the program is interactive, make it output a short notice like this
when it starts in an interactive mode:

    Gnomovision version 69, Copyright (C) year name of author
    Gnomovision comes with ABSOLUTELY NO WARRANTY; for details type `show w'.
    This is free software, and you are welcome to redistribute it
    under certain conditions; type `show c' for details.

The hypothetical commands `show w' and `show c' should show the appropriate
parts of the General Public License.  Of course, the commands you use may
be called something other than `show w' and `show c'; they could even be
mouse-clicks or menu items--whatever suits your program.

You should also get your employer (if you work as a programmer) or your
school, if any, to sign a "copyright disclaimer" for the program, if
necessary.  Here is a sample; alter the names:

  Yoyodyne, Inc., hereby disclaims all copyright interest in the program
  `Gnomovision' (which makes passes at compilers) written by James Hacker.

  <signature of Moe Ghoul>, 1 April 1989
  Moe Ghoul, President of Vice

This General Public License does not permit incorporating your program into
proprietary programs.  If your program is a subroutine library, you may
consider it more useful to permit linking proprietary applications with the
library.  If this is what you want to do, use the GNU Lesser General
Public License instead of this License.
```

### GNU Lesser General Public License v2.1 or later (LGPL-2.1-or-later)

GNU Project (https://www.gnu.org/licenses/old-licenses/lgpl-2.1.txt). Reached only via disjunctions (see inventory: `r-efi`), where the MIT/Apache-2.0 alternatives can be chosen instead.

```text
                  GNU LESSER GENERAL PUBLIC LICENSE
                       Version 2.1, February 1999

 Copyright (C) 1991, 1999 Free Software Foundation, Inc.
 <https://fsf.org/>
 Everyone is permitted to copy and distribute verbatim copies
 of this license document, but changing it is not allowed.

[This is the first released version of the Lesser GPL.  It also counts
 as the successor of the GNU Library Public License, version 2, hence
 the version number 2.1.]

                            Preamble

  The licenses for most software are designed to take away your
freedom to share and change it.  By contrast, the GNU General Public
Licenses are intended to guarantee your freedom to share and change
free software--to make sure the software is free for all its users.

  This license, the Lesser General Public License, applies to some
specially designated software packages--typically libraries--of the
Free Software Foundation and other authors who decide to use it.  You
can use it too, but we suggest you first think carefully about whether
this license or the ordinary General Public License is the better
strategy to use in any particular case, based on the explanations below.

  When we speak of free software, we are referring to freedom of use,
not price.  Our General Public Licenses are designed to make sure that
you have the freedom to distribute copies of free software (and charge
for this service if you wish); that you receive source code or can get
it if you want it; that you can change the software and use pieces of
it in new free programs; and that you are informed that you can do
these things.

  To protect your rights, we need to make restrictions that forbid
distributors to deny you these rights or to ask you to surrender these
rights.  These restrictions translate to certain responsibilities for
you if you distribute copies of the library or if you modify it.

  For example, if you distribute copies of the library, whether gratis
or for a fee, you must give the recipients all the rights that we gave
you.  You must make sure that they, too, receive or can get the source
code.  If you link other code with the library, you must provide
complete object files to the recipients, so that they can relink them
with the library after making changes to the library and recompiling
it.  And you must show them these terms so they know their rights.

  We protect your rights with a two-step method: (1) we copyright the
library, and (2) we offer you this license, which gives you legal
permission to copy, distribute and/or modify the library.

  To protect each distributor, we want to make it very clear that
there is no warranty for the free library.  Also, if the library is
modified by someone else and passed on, the recipients should know
that what they have is not the original version, so that the original
author's reputation will not be affected by problems that might be
introduced by others.

  Finally, software patents pose a constant threat to the existence of
any free program.  We wish to make sure that a company cannot
effectively restrict the users of a free program by obtaining a
restrictive license from a patent holder.  Therefore, we insist that
any patent license obtained for a version of the library must be
consistent with the full freedom of use specified in this license.

  Most GNU software, including some libraries, is covered by the
ordinary GNU General Public License.  This license, the GNU Lesser
General Public License, applies to certain designated libraries, and
is quite different from the ordinary General Public License.  We use
this license for certain libraries in order to permit linking those
libraries into non-free programs.

  When a program is linked with a library, whether statically or using
a shared library, the combination of the two is legally speaking a
combined work, a derivative of the original library.  The ordinary
General Public License therefore permits such linking only if the
entire combination fits its criteria of freedom.  The Lesser General
Public License permits more lax criteria for linking other code with
the library.

  We call this license the "Lesser" General Public License because it
does Less to protect the user's freedom than the ordinary General
Public License.  It also provides other free software developers Less
of an advantage over competing non-free programs.  These disadvantages
are the reason we use the ordinary General Public License for many
libraries.  However, the Lesser license provides advantages in certain
special circumstances.

  For example, on rare occasions, there may be a special need to
encourage the widest possible use of a certain library, so that it becomes
a de-facto standard.  To achieve this, non-free programs must be
allowed to use the library.  A more frequent case is that a free
library does the same job as widely used non-free libraries.  In this
case, there is little to gain by limiting the free library to free
software only, so we use the Lesser General Public License.

  In other cases, permission to use a particular library in non-free
programs enables a greater number of people to use a large body of
free software.  For example, permission to use the GNU C Library in
non-free programs enables many more people to use the whole GNU
operating system, as well as its variant, the GNU/Linux operating
system.

  Although the Lesser General Public License is Less protective of the
users' freedom, it does ensure that the user of a program that is
linked with the Library has the freedom and the wherewithal to run
that program using a modified version of the Library.

  The precise terms and conditions for copying, distribution and
modification follow.  Pay close attention to the difference between a
"work based on the library" and a "work that uses the library".  The
former contains code derived from the library, whereas the latter must
be combined with the library in order to run.

                  GNU LESSER GENERAL PUBLIC LICENSE
   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

  0. This License Agreement applies to any software library or other
program which contains a notice placed by the copyright holder or
other authorized party saying it may be distributed under the terms of
this Lesser General Public License (also called "this License").
Each licensee is addressed as "you".

  A "library" means a collection of software functions and/or data
prepared so as to be conveniently linked with application programs
(which use some of those functions and data) to form executables.

  The "Library", below, refers to any such software library or work
which has been distributed under these terms.  A "work based on the
Library" means either the Library or any derivative work under
copyright law: that is to say, a work containing the Library or a
portion of it, either verbatim or with modifications and/or translated
straightforwardly into another language.  (Hereinafter, translation is
included without limitation in the term "modification".)

  "Source code" for a work means the preferred form of the work for
making modifications to it.  For a library, complete source code means
all the source code for all modules it contains, plus any associated
interface definition files, plus the scripts used to control compilation
and installation of the library.

  Activities other than copying, distribution and modification are not
covered by this License; they are outside its scope.  The act of
running a program using the Library is not restricted, and output from
such a program is covered only if its contents constitute a work based
on the Library (independent of the use of the Library in a tool for
writing it).  Whether that is true depends on what the Library does
and what the program that uses the Library does.

  1. You may copy and distribute verbatim copies of the Library's
complete source code as you receive it, in any medium, provided that
you conspicuously and appropriately publish on each copy an
appropriate copyright notice and disclaimer of warranty; keep intact
all the notices that refer to this License and to the absence of any
warranty; and distribute a copy of this License along with the
Library.

  You may charge a fee for the physical act of transferring a copy,
and you may at your option offer warranty protection in exchange for a
fee.

  2. You may modify your copy or copies of the Library or any portion
of it, thus forming a work based on the Library, and copy and
distribute such modifications or work under the terms of Section 1
above, provided that you also meet all of these conditions:

    a) The modified work must itself be a software library.

    b) You must cause the files modified to carry prominent notices
    stating that you changed the files and the date of any change.

    c) You must cause the whole of the work to be licensed at no
    charge to all third parties under the terms of this License.

    d) If a facility in the modified Library refers to a function or a
    table of data to be supplied by an application program that uses
    the facility, other than as an argument passed when the facility
    is invoked, then you must make a good faith effort to ensure that,
    in the event an application does not supply such function or
    table, the facility still operates, and performs whatever part of
    its purpose remains meaningful.

    (For example, a function in a library to compute square roots has
    a purpose that is entirely well-defined independent of the
    application.  Therefore, Subsection 2d requires that any
    application-supplied function or table used by this function must
    be optional: if the application does not supply it, the square
    root function must still compute square roots.)

These requirements apply to the modified work as a whole.  If
identifiable sections of that work are not derived from the Library,
and can be reasonably considered independent and separate works in
themselves, then this License, and its terms, do not apply to those
sections when you distribute them as separate works.  But when you
distribute the same sections as part of a whole which is a work based
on the Library, the distribution of the whole must be on the terms of
this License, whose permissions for other licensees extend to the
entire whole, and thus to each and every part regardless of who wrote
it.

Thus, it is not the intent of this section to claim rights or contest
your rights to work written entirely by you; rather, the intent is to
exercise the right to control the distribution of derivative or
collective works based on the Library.

In addition, mere aggregation of another work not based on the Library
with the Library (or with a work based on the Library) on a volume of
a storage or distribution medium does not bring the other work under
the scope of this License.

  3. You may opt to apply the terms of the ordinary GNU General Public
License instead of this License to a given copy of the Library.  To do
this, you must alter all the notices that refer to this License, so
that they refer to the ordinary GNU General Public License, version 2,
instead of to this License.  (If a newer version than version 2 of the
ordinary GNU General Public License has appeared, then you can specify
that version instead if you wish.)  Do not make any other change in
these notices.

  Once this change is made in a given copy, it is irreversible for
that copy, so the ordinary GNU General Public License applies to all
subsequent copies and derivative works made from that copy.

  This option is useful when you wish to copy part of the code of
the Library into a program that is not a library.

  4. You may copy and distribute the Library (or a portion or
derivative of it, under Section 2) in object code or executable form
under the terms of Sections 1 and 2 above provided that you accompany
it with the complete corresponding machine-readable source code, which
must be distributed under the terms of Sections 1 and 2 above on a
medium customarily used for software interchange.

  If distribution of object code is made by offering access to copy
from a designated place, then offering equivalent access to copy the
source code from the same place satisfies the requirement to
distribute the source code, even though third parties are not
compelled to copy the source along with the object code.

  5. A program that contains no derivative of any portion of the
Library, but is designed to work with the Library by being compiled or
linked with it, is called a "work that uses the Library".  Such a
work, in isolation, is not a derivative work of the Library, and
therefore falls outside the scope of this License.

  However, linking a "work that uses the Library" with the Library
creates an executable that is a derivative of the Library (because it
contains portions of the Library), rather than a "work that uses the
library".  The executable is therefore covered by this License.
Section 6 states terms for distribution of such executables.

  When a "work that uses the Library" uses material from a header file
that is part of the Library, the object code for the work may be a
derivative work of the Library even though the source code is not.
Whether this is true is especially significant if the work can be
linked without the Library, or if the work is itself a library.  The
threshold for this to be true is not precisely defined by law.

  If such an object file uses only numerical parameters, data
structure layouts and accessors, and small macros and small inline
functions (ten lines or less in length), then the use of the object
file is unrestricted, regardless of whether it is legally a derivative
work.  (Executables containing this object code plus portions of the
Library will still fall under Section 6.)

  Otherwise, if the work is a derivative of the Library, you may
distribute the object code for the work under the terms of Section 6.
Any executables containing that work also fall under Section 6,
whether or not they are linked directly with the Library itself.

  6. As an exception to the Sections above, you may also combine or
link a "work that uses the Library" with the Library to produce a
work containing portions of the Library, and distribute that work
under terms of your choice, provided that the terms permit
modification of the work for the customer's own use and reverse
engineering for debugging such modifications.

  You must give prominent notice with each copy of the work that the
Library is used in it and that the Library and its use are covered by
this License.  You must supply a copy of this License.  If the work
during execution displays copyright notices, you must include the
copyright notice for the Library among them, as well as a reference
directing the user to the copy of this License.  Also, you must do one
of these things:

    a) Accompany the work with the complete corresponding
    machine-readable source code for the Library including whatever
    changes were used in the work (which must be distributed under
    Sections 1 and 2 above); and, if the work is an executable linked
    with the Library, with the complete machine-readable "work that
    uses the Library", as object code and/or source code, so that the
    user can modify the Library and then relink to produce a modified
    executable containing the modified Library.  (It is understood
    that the user who changes the contents of definitions files in the
    Library will not necessarily be able to recompile the application
    to use the modified definitions.)

    b) Use a suitable shared library mechanism for linking with the
    Library.  A suitable mechanism is one that (1) uses at run time a
    copy of the library already present on the user's computer system,
    rather than copying library functions into the executable, and (2)
    will operate properly with a modified version of the library, if
    the user installs one, as long as the modified version is
    interface-compatible with the version that the work was made with.

    c) Accompany the work with a written offer, valid for at
    least three years, to give the same user the materials
    specified in Subsection 6a, above, for a charge no more
    than the cost of performing this distribution.

    d) If distribution of the work is made by offering access to copy
    from a designated place, offer equivalent access to copy the above
    specified materials from the same place.

    e) Verify that the user has already received a copy of these
    materials or that you have already sent this user a copy.

  For an executable, the required form of the "work that uses the
Library" must include any data and utility programs needed for
reproducing the executable from it.  However, as a special exception,
the materials to be distributed need not include anything that is
normally distributed (in either source or binary form) with the major
components (compiler, kernel, and so on) of the operating system on
which the executable runs, unless that component itself accompanies
the executable.

  It may happen that this requirement contradicts the license
restrictions of other proprietary libraries that do not normally
accompany the operating system.  Such a contradiction means you cannot
use both them and the Library together in an executable that you
distribute.

  7. You may place library facilities that are a work based on the
Library side-by-side in a single library together with other library
facilities not covered by this License, and distribute such a combined
library, provided that the separate distribution of the work based on
the Library and of the other library facilities is otherwise
permitted, and provided that you do these two things:

    a) Accompany the combined library with a copy of the same work
    based on the Library, uncombined with any other library
    facilities.  This must be distributed under the terms of the
    Sections above.

    b) Give prominent notice with the combined library of the fact
    that part of it is a work based on the Library, and explaining
    where to find the accompanying uncombined form of the same work.

  8. You may not copy, modify, sublicense, link with, or distribute
the Library except as expressly provided under this License.  Any
attempt otherwise to copy, modify, sublicense, link with, or
distribute the Library is void, and will automatically terminate your
rights under this License.  However, parties who have received copies,
or rights, from you under this License will not have their licenses
terminated so long as such parties remain in full compliance.

  9. You are not required to accept this License, since you have not
signed it.  However, nothing else grants you permission to modify or
distribute the Library or its derivative works.  These actions are
prohibited by law if you do not accept this License.  Therefore, by
modifying or distributing the Library (or any work based on the
Library), you indicate your acceptance of this License to do so, and
all its terms and conditions for copying, distributing or modifying
the Library or works based on it.

  10. Each time you redistribute the Library (or any work based on the
Library), the recipient automatically receives a license from the
original licensor to copy, distribute, link with or modify the Library
subject to these terms and conditions.  You may not impose any further
restrictions on the recipients' exercise of the rights granted herein.
You are not responsible for enforcing compliance by third parties with
this License.

  11. If, as a consequence of a court judgment or allegation of patent
infringement or for any other reason (not limited to patent issues),
conditions are imposed on you (whether by court order, agreement or
otherwise) that contradict the conditions of this License, they do not
excuse you from the conditions of this License.  If you cannot
distribute so as to satisfy simultaneously your obligations under this
License and any other pertinent obligations, then as a consequence you
may not distribute the Library at all.  For example, if a patent
license would not permit royalty-free redistribution of the Library by
all those who receive copies directly or indirectly through you, then
the only way you could satisfy both it and this License would be to
refrain entirely from distribution of the Library.

If any portion of this section is held invalid or unenforceable under any
particular circumstance, the balance of the section is intended to apply,
and the section as a whole is intended to apply in other circumstances.

It is not the purpose of this section to induce you to infringe any
patents or other property right claims or to contest validity of any
such claims; this section has the sole purpose of protecting the
integrity of the free software distribution system which is
implemented by public license practices.  Many people have made
generous contributions to the wide range of software distributed
through that system in reliance on consistent application of that
system; it is up to the author/donor to decide if he or she is willing
to distribute software through any other system and a licensee cannot
impose that choice.

This section is intended to make thoroughly clear what is believed to
be a consequence of the rest of this License.

  12. If the distribution and/or use of the Library is restricted in
certain countries either by patents or by copyrighted interfaces, the
original copyright holder who places the Library under this License may add
an explicit geographical distribution limitation excluding those countries,
so that distribution is permitted only in or among countries not thus
excluded.  In such case, this License incorporates the limitation as if
written in the body of this License.

  13. The Free Software Foundation may publish revised and/or new
versions of the Lesser General Public License from time to time.
Such new versions will be similar in spirit to the present version,
but may differ in detail to address new problems or concerns.

Each version is given a distinguishing version number.  If the Library
specifies a version number of this License which applies to it and
"any later version", you have the option of following the terms and
conditions either of that version or of any later version published by
the Free Software Foundation.  If the Library does not specify a
license version number, you may choose any version ever published by
the Free Software Foundation.

  14. If you wish to incorporate parts of the Library into other free
programs whose distribution conditions are incompatible with these,
write to the author to ask for permission.  For software which is
copyrighted by the Free Software Foundation, write to the Free
Software Foundation; we sometimes make exceptions for this.  Our
decision will be guided by the two goals of preserving the free status
of all derivatives of our free software and of promoting the sharing
and reuse of software generally.

                            NO WARRANTY

  15. BECAUSE THE LIBRARY IS LICENSED FREE OF CHARGE, THERE IS NO
WARRANTY FOR THE LIBRARY, TO THE EXTENT PERMITTED BY APPLICABLE LAW.
EXCEPT WHEN OTHERWISE STATED IN WRITING THE COPYRIGHT HOLDERS AND/OR
OTHER PARTIES PROVIDE THE LIBRARY "AS IS" WITHOUT WARRANTY OF ANY
KIND, EITHER EXPRESSED OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE.  THE ENTIRE RISK AS TO THE QUALITY AND PERFORMANCE OF THE
LIBRARY IS WITH YOU.  SHOULD THE LIBRARY PROVE DEFECTIVE, YOU ASSUME
THE COST OF ALL NECESSARY SERVICING, REPAIR OR CORRECTION.

  16. IN NO EVENT UNLESS REQUIRED BY APPLICABLE LAW OR AGREED TO IN
WRITING WILL ANY COPYRIGHT HOLDER, OR ANY OTHER PARTY WHO MAY MODIFY
AND/OR REDISTRIBUTE THE LIBRARY AS PERMITTED ABOVE, BE LIABLE TO YOU
FOR DAMAGES, INCLUDING ANY GENERAL, SPECIAL, INCIDENTAL OR
CONSEQUENTIAL DAMAGES ARISING OUT OF THE USE OR INABILITY TO USE THE
LIBRARY (INCLUDING BUT NOT LIMITED TO LOSS OF DATA OR DATA BEING
RENDERED INACCURATE OR LOSSES SUSTAINED BY YOU OR THIRD PARTIES OR A
FAILURE OF THE LIBRARY TO OPERATE WITH ANY OTHER SOFTWARE), EVEN IF
SUCH HOLDER OR OTHER PARTY HAS BEEN ADVISED OF THE POSSIBILITY OF SUCH
DAMAGES.

                     END OF TERMS AND CONDITIONS

           How to Apply These Terms to Your New Libraries

  If you develop a new library, and you want it to be of the greatest
possible use to the public, we recommend making it free software that
everyone can redistribute and change.  You can do so by permitting
redistribution under these terms (or, alternatively, under the terms of the
ordinary General Public License).

  To apply these terms, attach the following notices to the library.  It is
safest to attach them to the start of each source file to most effectively
convey the exclusion of warranty; and each file should have at least the
"copyright" line and a pointer to where the full notice is found.

    <one line to give the library's name and a brief idea of what it does.>
    Copyright (C) <year>  <name of author>

    This library is free software; you can redistribute it and/or
    modify it under the terms of the GNU Lesser General Public
    License as published by the Free Software Foundation; either
    version 2.1 of the License, or (at your option) any later version.

    This library is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
    Lesser General Public License for more details.

    You should have received a copy of the GNU Lesser General Public
    License along with this library; if not, see <https://www.gnu.org/licenses/>.

Also add information on how to contact you by electronic and paper mail.

You should also get your employer (if you work as a programmer) or your
school, if any, to sign a "copyright disclaimer" for the library, if
necessary.  Here is a sample; alter the names:

  Yoyodyne, Inc., hereby disclaims all copyright interest in the
  library `Frob' (a library for tweaking knobs) written by James Random Hacker.

  <signature of Moe Ghoul>, 1 April 1990
  Moe Ghoul, President of Vice

That's all there is to it!
```

### LLVM Exception to the Apache 2.0 License

As shipped in the `rustix` crate's `LICENSE-Apache-2.0_WITH_LLVM-exception` file (SPDX exception `LLVM-exception`).

```text
--- LLVM Exceptions to the Apache 2.0 License ----

As an exception, if, as a result of your compiling your source code, portions
of this Software are embedded into an Object form of such source code, you
may redistribute such embedded portions in such Object form without complying
with the conditions of Sections 4(a), 4(b) and 4(d) of the License.

In addition, if you combine or link compiled forms of this Software with
software that is licensed under the GPLv2 ("Combined Software") and if a
court of competent jurisdiction determines that the patent provision (Section
3), the indemnity provision (Section 9) or other Section of the License
conflicts with the conditions of the GPLv2, you may retroactively and
prospectively choose to deem waived or otherwise exclude such Section(s) of
the License, but only in their entirety and only with respect to the Combined
Software.
```
