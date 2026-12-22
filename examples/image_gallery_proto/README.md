# image_gallery_proto — the image node fixture (issue #36)

A focused IR project exercising the canvas renderer's `image` leaf: every fit
mode, crop, focal position, sizing behavior, and the placeholder + diagnostic
fallbacks, in one frame. Flatten project layout — every document sits at the
same level as `project.json`, following the same conventions as
[../hello_tabs_proto](../hello_tabs_proto/README.md).

## Files

| file                 | role                                                                             |
| -------------------- | -------------------------------------------------------------------------------- |
| `project.json`       | workspace entry point; declares `assets_root: "assets"`                          |
| `gallery.board.json` | the board: places `gallery.frame.json` once at `(0, 0)` on an 8px grid           |
| `gallery.frame.json` | the frame: the gallery node tree (envelope + root node)                          |
| `gallery.theme.json` | the `gallery` / `light` theme: color and space groups                            |
| `assets/stripe.png`  | a 4x2 PNG (left half red, right half blue) — the wide test image                 |
| `assets/stripe.jpg`  | a 2x4 JPEG (top half green, bottom half yellow) — the tall test image, JPEG path |
| `assets/tiny.gif`    | a 2x2 GIF — exercises the unsupported-format diagnostic (only PNG/JPEG paint)    |
| `README.md`          | this file                                                                        |

## What the frame covers

`image.src` resolves against the project's `assets_root` only (issue #36). The
frame viewport is 480x720.

| node              | case                                                                                                   |
| ----------------- | ------------------------------------------------------------------------------------------------------ |
| `pic-fill`        | default `fit: "fill"`: the 4x2 source stretches into the fixed 120x60 box                              |
| `pic-contain`     | `fit: "contain"`: uniform scale to fit inside 120x60, centered (letterboxed)                           |
| `pic-cover`       | `fit: "cover"`: uniform scale to cover 60x60, centered (overflow clipped)                              |
| `pic-none`        | `fit: "none"`: intrinsic 4x2 size centered in the 120x60 box                                           |
| `pic-scale-down`  | `fit: "scale-down"` in a 3x3 box smaller than the intrinsic size: behaves like `contain`               |
| `pic-cropped`     | `crop: { x: 2, y: 0, width: 2, height: 2 }`: only the blue right half of the source paints             |
| `pic-focal`       | `fit: "cover"` with `position: { x: 0, y: 1 }`: the left-edge focal point keeps the red half visible   |
| `pic-jpg`         | the JPEG asset paints through the same path (2x4 source, `contain` in 40x80)                           |
| `pic-hug`         | no sizing props: the image hugs its intrinsic 4x2 size (replaced-element default)                      |
| `pic-missing`     | `src: "missing.png"`: unresolvable source → identified placeholder + `missing-image-asset` diagnostic  |
| `pic-unsupported` | `src: "tiny.gif"`: unsupported format → identified placeholder + `unsupported-image-format` diagnostic |
