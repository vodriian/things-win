# Third-party code

## things3-cloud

Protocol details, field meanings, the ID scheme, note-delta handling and the
view rules are ported from [evanpurkhiser/things3-cloud](https://github.com/evanpurkhiser/things3-cloud)
v0.10.1 (`src/wire/*`, `src/ids/things_id.rs`, `src/client.rs`, `src/store/*`,
`src/commands/today.rs`, `src/commands/upcoming.rs`).

```
MIT License

Copyright (c) Evan Purkhiser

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

## omarchy-things

Sync caps and several bug fixes in the view rules follow observations from
[reysu/omarchy-things](https://github.com/reysu/omarchy-things) (MIT). No code
is copied.

## Zed `gpui_tokio`

`crates/things-win/src/runtime.rs` follows the approach of Zed's unpublished
`crates/gpui_tokio` (Apache-2.0): own a tokio runtime as a GPUI global and
await its join handles from GPUI tasks.

## Libraries

GPUI and GPUI Kit (Apache-2.0), Lucide icons via `gpui-kit-assets` (ISC),
and the crates listed in `Cargo.lock`, each under its own license.
