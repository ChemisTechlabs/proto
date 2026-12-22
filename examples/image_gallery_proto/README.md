# image_gallery_proto — the image node fixture (issue #36)

Focused IR project exercising the canvas renderer's `image` leaf: every fit
mode, crop, focal position, sizing behavior, and placeholder + diagnostic
fallbacks, in one frame. Flatten project layout — every document sits at same
level as `project.json`, following same conventions as
[../hello_tabs_proto](../hello_tabs_proto/README.md).

## Files

| file                 | role                                                                       |
| -------------------- | -------------------------------------------------------------------------- |
| `project.json`       | workspace entry point; declares `assets_root: "assets"`                    |
| `gallery.board.json` | board: places `gallery.frame.json` once at `(0, 0)` on 8px grid            |
| `gallery.frame.json` | frame: gallery node tree (envelope + root node)                            |
| `gallery.theme.json` | `gallery` / `light` theme: color and space groups                          |
| `assets/stripe.png`  | 4x2 PNG (left half red, right half blue) — wide test image                 |
| `assets/stripe.jpg`  | 2x4 JPEG (top half green, bottom half yellow) — tall test image, JPEG path |
| `assets/tiny.gif`    | 2x2 GIF — exercises unsupported-format diagnostic (only PNG/JPEG paint)    |
| `README.md`          | this file                                                                  |

## What the frame covers

`image.src` resolves against the project's `assets_root` only (issue #36). Frame
viewport 480x720.

| node              | case                                                                                                   |
| ----------------- | ------------------------------------------------------------------------------------------------------ |
| `pic-fill`        | default `fit: "fill"`: 4x2 source stretches into fixed 120x60 box                                      |
| `pic-contain`     | `fit: "contain"`: uniform scale to fit inside 120x60, centered (letterboxed)                           |
| `pic-cover`       | `fit: "cover"`: uniform scale to cover 60x60, centered (overflow clipped)                              |
| `pic-none`        | `fit: "none"`: intrinsic 4x2 size centered in 120x60 box                                               |
| `pic-scale-down`  | `fit: "scale-down"` in 3x3 box smaller than intrinsic size: behaves like `contain`                     |
| `pic-cropped`     | `crop: { x: 2, y: 0, width: 2, height: 2 }`: only blue right half of source paints                     |
| `pic-focal`       | `fit: "cover"` with `position: { x: 0, y: 1 }`: left-edge focal point keeps red half visible           |
| `pic-jpg`         | JPEG asset paints through same path (2x4 source, `contain` in 40x80)                                   |
| `pic-hug`         | no sizing props: image hugs its intrinsic 4x2 size (replaced-element default)                          |
| `pic-missing`     | `src: "missing.png"`: unresolvable source → identified placeholder + `missing-image-asset` diagnostic  |
| `pic-unsupported` | `src: "tiny.gif"`: unsupported format → identified placeholder + `unsupported-image-format` diagnostic |
