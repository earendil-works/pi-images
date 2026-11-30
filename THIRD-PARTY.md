# Third-party code in pi-images.wasm

`pi-images.wasm` is compiled from this repository's Rust code and these crates (versions pinned in `Cargo.lock`).
Each is used under one of the licences it offers.

| crate | version | licence |
| --- | --- | --- |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| byteorder-lite | 0.1.0 | Unlicense OR MIT |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 |
| flate2 | 1.1.11 | MIT OR Apache-2.0 |
| gif | 0.13.3 | MIT OR Apache-2.0 |
| image | 0.25.10 | MIT OR Apache-2.0 |
| image-webp | 0.2.4 | MIT OR Apache-2.0 |
| jpeg-decoder | 0.3.2 | MIT OR Apache-2.0 |
| jpeg-encoder | 0.7.1 | (MIT OR Apache-2.0) AND IJG |
| miniz_oxide | 0.8.9, 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 |
| quick-error | 2.0.1 | MIT OR Apache-2.0 |
| simd-adler32 | 0.3.10 | MIT |
| weezl | 0.1.12 | MIT OR Apache-2.0 |

## The Independent JPEG Group

The JPEG encoder (`jpeg-encoder`'s forward DCT, ported from mozjpeg) is based in part on the work of the Independent
JPEG Group. Its terms, for those portions:

> This software is copyright (C) 1991-2020, Thomas G. Lane, Guido Vollbeding. All Rights Reserved except as specified
> below.
>
> Permission is hereby granted to use, copy, modify, and distribute this software (or portions thereof) for any
> purpose, without fee, subject to these conditions:
> (1) If any part of the source code for this software is distributed, then this README file must be included, with
> this copyright and no-warranty notice unaltered; and any additions, deletions, or changes to the original files must
> be clearly indicated in accompanying documentation.
> (2) If only executable code is distributed, then the accompanying documentation must state that "this software is
> based in part on the work of the Independent JPEG Group".
> (3) Permission for use of this software is granted only if the user accepts full responsibility for any undesirable
> consequences; the authors accept NO LIABILITY for damages of any kind.
>
> These conditions apply to any software derived from or based on the IJG code, not just to the unmodified library.
> If you use our work, you ought to acknowledge us.
>
> Permission is NOT granted for the use of any IJG author's name or company name in advertising or publicity relating
> to this software or products derived from it. This software may be referred to only as "the Independent JPEG Group's
> software".
>
> We specifically permit and encourage the use of this software as the basis of commercial products, provided that all
> warranty or liability claims are assumed by the product vendor.

The authors make NO WARRANTY or representation, either express or implied, with respect to that software, its quality,
accuracy, merchantability, or fitness for a particular purpose. It is provided "AS IS", and you, its user, assume the
entire risk as to its quality and accuracy.
