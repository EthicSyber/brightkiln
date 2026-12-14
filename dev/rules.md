# Rules for every piece

A piece's prompt can add rules or lift one for that piece; otherwise these hold.

## API and results

- Public API changes only when the piece calls for them. `ImageMeta` and `Limits` get new fields only when a piece
  says so. `imaging::Format` is `#[non_exhaustive]`.
- Existing results unchanged: every codec's decode and encode, filters, resampling, adjustments and compositing stay
  bit-identical; existing tests pass unchanged (say if one must change, and why).
- No new `pub const`: cbindgen exports every public constant into the C header. A Rust-only `pub const` that is truly
  needed goes in `[export] exclude` in `cbindgen.toml`, and one holding a struct or array literal is built through a
  private `const fn` (an excluded literal still leaves blank lines in the header).
- The cbindgen 0.26.0 header must stay as committed unless the piece changes the C API (`scripts/check_header.sh`).
- The C API keeps the conventions `scripts/audit_api.py --check` checks (run by `tests/api_conventions.rs`): a call
  that can fail returns a status, a `_new` has a `_free`, handle out-parameters are `out_*`, Python names every C
  call (or the script's `C_ONLY` lists it with the reason). A new value-returning call goes in its `VALUE_CALLS` only
  if it truly cannot fail.
- An options struct that is likely to grow (the editor's, a service's settings) starts with `size_t struct_size`
  that its `_defaults` call sets, and the library reads only the fields that size covers (0.36 1c2b,
  `BkEditorOptions`); small structs passed often (blit, tile body, window options) stay fixed.
- Rust takes and gives modes as enums (`#[repr(u32)]`, `From`/`TryFrom<u32>` with the C numbers); C and Python
  keep the numbers (0.36 1c2b). A `#[repr(C)]` struct C fills keeps `u32` fields: a bad number in an enum field
  would be undefined behaviour.

## Safety

- Never panic on any input.
- Integer arithmetic on attacker-controlled values uses `wrapping_*` or a proven bound, and must hold in debug builds
  too (debug builds catch overflow that release corpus checks can't). Mask bytes out of packed `u32` pixels before
  signed arithmetic.
- No `unsafe` in the codecs.

## Tests

- New tests for each new path, especially its edges. A test of a fast path checks that the path was really taken
  (a crate-private counter or switch, compiled only under `cfg(test)`, so release costs nothing) and compares with
  the slow path.
- Lib unit tests can use the VP8L test writer through `crate::imaging::webp::webp_fix` (`tests/support/webp_fix.rs`
  included with `#[path]`).
- Python tests that need numpy or scipy `pytest.importorskip` them.

## Lints (the Mac runs clippy 1.99; check these by hand)

- `chunks_exact(N)` / `chunks_exact_mut(N)` with a constant N: use `as_chunks::<N>()` / `as_chunks_mut::<N>()`.
- `x % n == 0`: use `is_multiple_of` (give literals a type, e.g. `0..1500u32`), tests and test RNGs too.
- `needless_range_loop`: use `zip` / `iter_mut().enumerate()`, test support code too.
- Also flagged: `unnecessary_lazy_evaluations` (`then_some`), `!(a <= b)` on floats, complex tuple types under
  `-W clippy::type_complexity` (use a type alias), `nonminimal_bool`, `manual_checked_div`,
  `field_reassign_with_default` (use `..ImageMeta::default()`), `single_element_loop`, `precedence` (`a | b * c` and
  `a << 24 | b` need parentheses, tests too), `unusual_byte_groupings` (hex in groups of four),
  `unnecessary_cast` (a literal tuple typed by its first element, `(1usize, 4usize, 2)`).
- More than 7 arguments fails `too_many_arguments`: group them into a struct or tuple, never `#[allow]`.
- A test-support method named `next` may trip `should_implement_trait`: name it otherwise.
- rustdoc `-D warnings` rejects redundant explicit link targets (write [`png`] where `png` is in scope). In
  `imaging::tiff` and `imaging::webp`, `Mode`, `Depth`, `ColorSpace` are not in scope for rustdoc: link them as
  [`Mode::Rgb`](super::Mode::Rgb).

## Docs

- Doc examples: compute expected bytes by hand carefully, or take a tiny file from a reference tool and its output
  from the reference decoder.
- PNG encoding with default options reduces to palette or grey when it can: use test images with more than 256
  colours, or `png::encode` with `reduce: false`.

## Changing what formats can do

- A change to `Format::can_encode` / `can_decode` or to what `for_format` accepts breaks old tests that assert the
  old answer: grep `tests/` for the format's name and `can_encode` before delivery.

## Delivery

- One tarball of changed and new files against the base commit; say if a file is deleted.
- Never deliver `fuzz/Cargo.lock` (generated) or temporary examples and test files (delete them first; clippy
  `--all-targets` lints them too).
- One CHANGELOG bullet per piece, under the previous piece's.
- `scripts/test_all.sh` runs every `tests/` file, so new test files need no new line.
