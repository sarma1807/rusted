# Phase 7 tuning (2026-12-23)

Rocky Linux 10.3, release build, invisible GNOME session. Repeat with
`scripts/build_app.sh measure target/big.txt` and `bench target/big.txt`
(`big-file` writes that file). Both fail if a target is missed.

## Ways of drawing (`GSK_RENDERER`)
| | window appears | empty app | 10 small files |
|---|---|---|---|
| cairo (processor) | 80 ms | 16 MB | 21 MB |
| vulkan (GTK default) | 252 ms | 20-30 MB | 44 MB |
| ngl | 294 ms | 44-67 MB | 74 MB |
| gl | 328-374 ms | 48-50 MB | 55 MB |

Text looks equally sharp with cairo and vulkan, also at 150 % scaling. Time of
95 % of the frames while scrolling, target 16 ms:

| | cairo | vulkan |
|---|---|---|
| source code, 1200x800 | 2.6 ms | 1.3 ms |
| source code, 2560x1600 | 6.4 ms | - |
| source code, 3840x2160 | 11 ms | 3-5 ms |
| 1 GB file, 2560x1600 | 9.4 ms | - |
| 1 GB file, 3840x2160 | 14 ms | 4.5 ms |

So the app uses cairo, except if a connected screen has more pixels than
`CPU_DRAWING_MAX_PIXELS` (2560x1600), where GTK chooses. Setting `GSK_RENDERER`
overrides both. These times are the app's own work per frame; what the graphics
card does after that is not included. One run right after writing the 1 GB file
showed frames of 40-73 ms, which did not come back.

## Results against the targets
- 10 small files: 21 MB, 12 above a blank window (9 MB). Target: 25 above
- 1 GB file, read to the end and scrolled: 18 MB, 9 above. Target: 100 above
- Window: about 80 ms, 153 ms at the very first start. Target: 300 ms
- Key press: at most 0.6 ms for 95 % of them, also in the 1 GB file and in a
  line of 1 MB

## Memory over time
Opening and closing 400 tabs levels off at about 21 MB. valgrind finds no
definite leaks in the unit tests of the core. `leaks` in the UI tests fails if
memory grows.
