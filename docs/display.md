# Front display pages

The front panel is 160 by 60 pixels. The Rust program writes pages to the
framebuffer, the Linux device that holds the screen pixels. It supports 16-bit
RGB565 and 32-bit XRGB8888 modes. It reads the pixel depth, virtual size, and
row stride from the system files for the framebuffer. The display driver
rotates the picture. The program does not rotate it again.

The service shows a system page with the host name, IPv4 address, uptime, load,
and CPU temperature. It also reads up to three lines from
`/run/cloudkey-display/extra`. It rotates normal pages every eight seconds by
default. A page that has passed its `ttl` is not shown. An alert page takes
priority and stays on screen until it is removed or expires.

The system page uses the first global IPv4 address with a network prefix. A
/32 alias does not hide the host address. Set `cloudkey.display.address` to
show fixed text. In the extra file, write a line as `Label: value` to set its
label. Otherwise, the first word becomes the label.

## Page format

Each plug-in command must print one JSON object to standard output. A program
can also write JSON files to `/run/cloudkey-display/pages/`. The service reads
each file as a separate page. A file's age starts at its modification time.
A plug-in page's age starts when its command succeeds.

A plug-in can exit successfully with empty or whitespace-only output when it
has no page to show. This removes its previous page and writes no error log.
For example, `printf ''` reports no page. A non-zero exit or invalid JSON is
still an error.

Use this version 1 format:

```json
{
  "version": 1,
  "title": "Resources",
  "ttl": 60,
  "items": [
    {"label": "Memory", "value": 72, "unit": "%", "bar": 72, "icon": "battery"},
    {"label": "Queue", "value": 8, "icon": "grid"}
  ]
}
```

The page must have a title, a positive `ttl` in seconds, and one to four items.
Each item needs a text `label` and a text or number `value`. `unit` and `icon` are
optional. A `bar` is optional and must be between 0 and 100. The optional `alert`
field must be a boolean. Text fields can contain up to 256 characters. The
page can use up to 65,536 bytes. Unknown icon names draw no icon. Supported
icons are `sun`, `house`, `battery`, `grid`, `pylon`, `thermometer`, `network`,
and `clock`.

The optional `flows` field adds moving dots between four items:

```json
{
  "version": 1,
  "title": "Power",
  "ttl": 30,
  "items": [
    {"label": "Solar", "value": "6.2", "unit": "kW", "icon": "sun"},
    {"label": "House", "value": "1.2", "unit": "kW", "icon": "house"},
    {"label": "Grid", "value": "0.0", "unit": "kW", "icon": "pylon"},
    {"label": "Battery", "value": 83, "unit": "%", "icon": "battery", "bar": 83}
  ],
  "flows": [
    {"from": 0, "to": 1, "level": 40},
    {"from": 0, "to": 3, "level": 100}
  ]
}
```

Use `flows` only with four items. Add up to six flows. Each `from` and `to` field is
an item index from 0 to 3. The indexes must differ. The `level` must be a number
from 0 to 100. A level of 0 draws no flow. An invalid flow makes the page
invalid.

A page with an active flow uses the FLOW layout. Item 0 is in the top-left
corner. Item 1 is in the top-right corner. Items 2 and 3 are in the lower
corners. Each corner shows the item's icon and a large value with its unit.
The value starts at 14 pixels and shrinks to 10 pixels before it is shortened
with three dots. The layout hides the title and labels.

Each flow has a faint lane that joins the facing edges of its two icons. The
lanes run across the top and bottom, along each side, or diagonally through the
centre. Bright dots move from its `from` item to its `to` item. The dots are
about eight pixels apart. They move at about 8 pixels per second at level 1
and about 40 pixels per second at level 100. The battery icon still uses its
`bar` value.

## Scene pages

A scene page draws a small animated picture. The renderer runs every frame on
the device. A plug-in only has to send the page when its data changes.

A scene page keeps `version`, `title`, and `ttl`. The title is page metadata.
Use scene `texts` to draw a title. A scene page can omit `items` or set it to
an empty array. It can include up to four normal items. The renderer does not
draw those items on a scene page. A scene page cannot use `flows`.

`scene` must be an object. Its `sprites` array is optional. Its `scenes` array
is required. `seed` is optional. Each scene needs `seconds`. Its `sky`,
`layers`, `actors`, `particles`, `texts`, and `columns` fields are optional.
An omitted array is empty. This small page shows the shape of the data:

```json
{
  "version": 1,
  "title": "Little world",
  "ttl": 60,
  "scene": {
    "seed": 31,
    "sprites": [
      {"name": "dot", "rows": [".f.", "fff", ".f."]}
    ],
    "scenes": [
      {
        "seconds": 10,
        "sky": {"fill": 1},
        "actors": [
          {"sprite": "dot", "x": 20, "y": 40, "behavior": "walk", "speed": 8}
        ]
      }
    ]
  }
}
```

The full example is in [examples/scene-page.json](../examples/scene-page.json).
The preview tool draws the entry, leave, and podium frames.

![World entry preview](images/display-scene-world.png)

![World leave preview](images/display-scene-leave.png)

![Podium preview](images/display-scene-podium.png)

### Sprites

`sprites` can contain up to 32 entries. Each entry has a unique `name` of up
to 32 characters and required `rows`. A sprite has 1 to 32 rows. Each row has
1 to 32 characters. Every row must have the same width. A character is one
pixel. `.` is transparent. `0` to `9` and `a` to `f` set grey from black to
white. The renderer maps a grey level to a value from 0 to 255.

An entry can have `frames`, with up to eight extra bitmaps. Each frame uses
the same size as `rows`. The renderer draws `rows` first, then the extra
frames. It repeats these frames at `fps` frames per second. `fps` defaults to
4 and must be from 0.1 to 30. A sprite without `frames` stays still.

### Scene timing and sky

`scenes` must contain 1 to 8 entries. Each entry needs `seconds` from 1 to
300. The total time of all scenes cannot exceed 1,800 seconds. The renderer
plays them in order and then starts again.

`seed` defaults to 1. It must be an integer from 0 to 4,294,967,295.

The animation clock starts when a page first appears. A refresh from the same
plug-in or file keeps that clock. A page that expires and later returns starts
again at zero. The renderer uses the page data and elapsed time to draw each
frame. It does not use wall-clock randomness.

The optional `sky` object has a `fill` level from 0 to 15. It defaults to 0.
The fill covers the full display. `stars` can contain up to 16 entries. Each
star needs integer `x` and `y` positions from -4,096 to 4,096. Its optional
`level` defaults to 12 and must be from 0 to 15. Its optional `period`
defaults to 1.5 seconds and must be from 0.1 to 30 seconds. The star brightens
and dims once during that period.

The optional `body` object draws one sprite in the sky. It needs a known
`sprite` name and integer `x` and `y` positions from -4,096 to 4,096. The
position is the top-left pixel of the sprite.

The renderer draws the sky first, then layers, columns, actors, and particles.
It draws all scene text, column labels and values, and actor name tags last.
This keeps text above the moving picture.

### Layers and actors

`layers` can contain up to eight entries. Each needs a known `sprite` and an
integer `y` position from -4,096 to 4,096. The sprite repeats across the
display. Its top edge is at `y`. The optional `speed` sets horizontal movement
in pixels per second. It defaults to 0 and must be from -64 to 64. A negative
speed moves the layer left. Use a short sprite for a ground row. Different
speeds make parallax: a slow layer appears farther away.

`actors` can contain up to 16 entries. Each needs a known `sprite`, numeric
`x` and `y` positions from -4,096 to 4,096, and a `behavior`. The actor position
is the top-left pixel. The optional `label` has up to 32 characters. The
renderer draws it in small text above the actor. The optional `speed` defaults
to 12 and must be from -64 to 64 pixels per second. Walk, enter, and leave use
this speed. Enter and leave actors need a non-zero speed.

The `behavior` value is one of these names:

| Behavior | Result | Extra fields |
| --- | --- | --- |
| `still` | Keep the actor at its start position. | None. |
| `walk` | Move the actor across the scene. | `walk_mode` and `range`. |
| `jump` | Move up and down on a repeated arc. | `height` and `period`. |
| `bob` | Move up and down with a smooth motion. | `amplitude` and `period`. |
| `swing` | Show the sprite frames in order. | Use sprite `frames`. |
| `enter` | Fade in while it moves from `x` toward `target`. | `target`, `delay`, `duration`. |
| `leave` | Move toward `target` while it fades out. | `target`, `delay`, `duration`. |

All actors with sprite frames animate at the sprite's `fps`. For `walk`,
`walk_mode` is `bounce` or `across`. It defaults to `bounce`. A bouncing actor
turns at the ends of its range. The optional `range` is two numbers from
-4,096 to 4,096. The second number must be larger. Without a range, the actor
bounces across the screen. An across actor wraps at the display edges.

For `jump`, `height` defaults to 8 and must be from 0 to 60 pixels. Its
`period` defaults to 1.5 and must be from 0.1 to 30 seconds. For `bob`,
`amplitude` defaults to 2 and must be from 0 to 20 pixels. Its `period` has
the same limits. `target` is a number from -4,096 to 4,096. `delay` defaults
to 0 and must be from 0 to 300 seconds. `duration` defaults to 1 and must be
from 0.1 to 30 seconds. Enter actors use `duration` for the fade-in. Leave
actors fade over at least the time they need to reach the target at their
speed.

### Particles

`particles` can contain up to eight emitters. Each emitter needs `kind`, `x`,
`y`, `rate`, and `lifetime`. `kind` is `burst`, `rain`, `sparkle`, or
`fountain`. The position uses numeric values from -4,096 to 4,096. The
optional `width` spreads particles from `x` across that many pixels. It
defaults to 0 and cannot exceed 160.

For `burst`, `rate` is the particle count. It must be from 0.1 to 64. The
renderer rounds it up. For other kinds, `rate` is particles per second and
must be from 0.1 to 24. `lifetime` must be from 0.1 to 10 seconds. The optional
`start` time defaults to 0 and must be from 0 to 300 seconds. The optional
`gravity` defaults to 8 and must be from -80 to 80 pixels per second squared.
The optional `level` defaults to 12 and must be from 0 to 15. A known `sprite`
can replace the single grey particle. A particle sprite must be no larger
than 4 by 4 pixels. The level sets its brightness when no sprite is given.

The renderer derives every particle from the page seed, scene time, emitter,
and particle number. It uses no wall-clock randomness. The same page and time
always produce the same frame.

### Text and columns

`texts` can contain up to eight entries. Each entry needs integer `x` and `y`
positions from -4,096 to 4,096. The optional `text` has up to 256 characters.
`text` is required except for `count-up`. `size` defaults to 8 and must be
from 4 to 16 pixels. `level` defaults to 15 and must be from 0 to 15.

The optional `effect` is `none`, `slide-in`, `blink`, `scroll`, or `count-up`.
It defaults to `none`. `side` is `left` or `right` and defaults to `left`.
It sets the entry side for `slide-in`. `speed` defaults to 16 and must be from
-64 to 64 pixels per second. It sets the scroll speed. `period` defaults to 1
and must be from 0.1 to 30 seconds. It sets the blink period. `duration`
defaults to 1 and must be from 0.1 to 30 seconds. It sets the slide time.

For `count-up`, `value` is required. It is an unsigned integer from 0 to
999,999,999. The renderer counts from zero to that value over the scene. It
uses commas between thousands. It ignores `text`. Do not set `value` for
other effects.

`columns` can contain up to eight entries. Each entry needs integer `x` and
`y` positions from -4,096 to 4,096, `width` from 1 to 160 pixels, and `height`
from 1 to 60 pixels. The column grows from zero to `height` over the scene.
Its optional `label` has up to 32 characters. Its optional `value` is an
unsigned integer from 0 to 999,999,999. The renderer counts this value from
zero to its target over the scene and adds commas between thousands. The label
and value stay just above the moving column top. The label is above the value.
Its optional `level` defaults to 12 and must be from 0 to 15. Its optional
`top` is a known sprite name. The renderer centers that sprite above the label
and value as the column grows. If the column has no label or value, the sprite
sits just above the column.

The example shows an entering figure, a figure that leaves, and three columns
with moving labels and values. The ground row, hills, and clouds move at
different speeds.

### Measure render speed

Run `cargo run --release --example bench_scene` to measure the example page.
The program warms the renderer, then prints milliseconds per frame and frames
per second. You can give a frame count after `--`. It uses 5,000 frames by
default. Run the same command on the target processor for its result.

The display loop and benchmark reuse one pixel buffer. The renderer keeps up to
512 rasterized character and size pairs. The first use stores a glyph image.
Later frames reuse it. If the cache is full, a new pair is rendered without
being stored.

The page limit remains 65,536 bytes. Invalid scene data rejects the full page
with an error. Sprite references must exist. The renderer clips drawing at the
display edges.

The renderer ignores invalid JSON and invalid pages. It limits each plug-in to
its configured timeout. A failed command does not stop the display loop. The
last good page stays available until its TTL expires.

## NixOS options

`cloudkey.display.enable` stays enabled by default. Add named plug-ins with
`cloudkey.display.pages`. Each plug-in has a shell `command`, an `interval` in
seconds, and a timeout in seconds. The default interval is 10 seconds. The
default timeout is 5 seconds.

```nix
cloudkey.display = {
  rotateSeconds = 8;
  fps = 25;
  dayLevel = 1.0;
  night = {
    start = "22:00";
    end = "07:00";
    level = 0.25;
    blank = false;
  };
};
```

The renderer uses `fps` frames per second while it shows a page with an active
flow or a scene. Set it from 1 to 239. The default is 25. It uses one frame
per second for other pages. It keeps an absolute frame schedule, so slow
writes do not add delay to later frames. It skips a write when the picture
has not changed.

Night times use the system's local time. If the start time is later than the
end time, the night period crosses midnight. `night.blank = true` turns the
panel off during that period. Day and night levels range from 0.0 to 1.0. Set
`cloudkey.display.fontPath` to use another TrueType or OpenType font. The
default font is Aileron Regular, released with no rights reserved.

The example plug-in in `examples/display-json-page.py` fetches a page from a
JSON URL. The matching NixOS module is in `examples/display-pages.nix`.

## Layout and care

One item uses a large value. Two items use two columns and one shared value
font size. Three or four items use a compact grid. Long text ends with three
dots. The renderer draws icons, bars, and text into a grey buffer. Text uses
anti-aliased font coverage.

The renderer moves the full picture by up to two pixels in a slow cycle. It
applies the day or night brightness before each write. It also applies this
shift and brightness to animated frames, including scene pages.

The display loop reuses its frame buffer. Run
`cargo test scene_rendering_benchmark_reports_frames_per_second -- --nocapture`
from the display crate directory to measure scene rendering speed. The test
prints frames per second and its estimate of one-core use at 25 frames per
second. Run it on the build host to measure that host.

The renderer puts tty 1 in graphics mode with the `KDSETMODE` ioctl. The
framebuffer console then draws no text or cursor over the pages. Boot messages
use a small font before the service starts. The renderer writes only changed
frames. It waits for `/dev/fb0` if the display driver loads late. Only root can
write page files. The service keeps the tty 1 login prompt disabled.
On `SIGTERM` or `SIGINT`, the renderer restores tty 1 to text mode before it
closes the terminal.

## Previews

These previews use generic sample values. They do not include live system
details. The flow preview shows its first animation frame. The scene previews
show fixed times from the two example scenes.

Run `cargo run --example render_previews -- ../../../docs/images` from the display
crate directory to rebuild the previews.

![Overview page](images/display-overview.png)

![Resource grid](images/display-resources.png)

![Alert page](images/display-alert.png)

![Flow page](images/display-flow.png)

![Scene world](images/display-scene-world.png)

![Scene podium](images/display-scene-podium.png)

Run `scripts/test-display.sh` from the repository root to run the Rust tests.
Use `cloudkey-display --png FILE` to write one PNG. Use
`cloudkey-display --png-dir DIR` to write each active page. Use
`cloudkey-display --frames DIR N` to write N frames of the selected page. The
frame count follows the configured `CLOUDKEY_DISPLAY_FPS` value.
