# Phase 2 risk check (2026-12-23)

Rocky Linux 10.3, GNOME on Wayland, 60 Hz, nouveau graphics driver, project on
a hard disk (174 MB/s). Optimised build. Test files: a 1 GB log with 9 million
lines, and a 1 GB file that is one single line.

- Blank window, private memory: 13-14 MB (Vulkan), 9 MB (software renderer)
- 1 GB file after scrolling: 24-28 MB (Vulkan), 21-22 MB (software). Target: at
  most 100 MB above blank
- Launch to first frame with the 1 GB file: 241-269 ms (Vulkan), 95-98 ms
  (software). Blank window: 226-238 ms and 70-72 ms
- Drawing code per frame: median about 1 ms, max 2.1 ms (excludes the renderer)
- Full line index of the 1 GB file: 6.3 s in the background, limited by the disk
- Snapshots work on XFS. An overwritten or truncated original does not affect
  the open file. Without snapshots, both kinds of change are detected

## Missed frames
1-20% of frames were late in the text view with the Vulkan and software
renderers, varying a lot between runs. A control window that changes one small
label per frame missed 6-13%. In back-to-back runs the two were about equal
(control 6-13%, text view 7-13%), so most of it comes from outside the text view
(desktop or graphics driver). Recheck in phase 7. The 16 ms
target is judged by our own drawing time, compared with this control.
GTK's OpenGL renderer was worst: 9-35% missed, 45-65 MB, 402-777 ms to start.

## Lessons for the real implementation
- Read uncached blocks off the UI thread: a hard disk seek can take longer than
  a frame. These scroll tests ran with the file already in the system cache.
- A snapshot does not share the system's cache with the original, so a large
  file is always read from disk once after opening.
- Snapshots need write permission in the file's folder; otherwise the
  change-detection fallback is used.
- Long lines containing non-ASCII text still need column checkpoints.

Run again with `cargo run --release -p riskcheck -- FILE` (or `blank`, `control`).
