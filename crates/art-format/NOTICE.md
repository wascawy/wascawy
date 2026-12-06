# Third-party notice

The `.art` decompressor (`src/decompress.rs`) and the file layout used by
the parser (`src/parse.rs`) are a port of `artparser.py` from
<https://github.com/m1el/mischief-re> (commit `6bc1b965`). The test file
`tests/data/empty.art` comes from the same repository.

The Rust code in that repository (`artparser-rs`) was not used as a source:
its decompressor is unfinished and its stroke decoder reads the wrong sign
bit for `dy`. Both the Python and Rust versions also swap the two halves
of the 10-bit stroke pressure; this crate reads them the other way round.

This crate is distributed under the MPL-2.0 (see `LICENSE` at the top of
the repository); the ported parts remain subject to the original MIT
license below, whose notice must be kept.

Original license:

```
MIT License

Copyright (c) 2020 Igor null <m1el.2027@gmail.com>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
