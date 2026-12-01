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
flow. Set it from 1 to 239. The default is 25. It uses one frame per second for other pages. It keeps
an absolute frame schedule, so slow writes do not add delay to later frames.
It skips a write when the picture has not changed.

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
shift and brightness to animated frames.

The renderer puts tty 1 in graphics mode with the `KDSETMODE` ioctl. The
framebuffer console then draws no text or cursor over the pages. Boot messages
use a small font before the service starts. The renderer writes only changed
frames. It waits for `/dev/fb0` if the display driver loads late. Only root can
write page files. The service keeps the tty 1 login prompt disabled.
On `SIGTERM` or `SIGINT`, the renderer restores tty 1 to text mode before it
closes the terminal.

## Previews

These previews use generic sample values. They do not include live system
details. The flow preview shows its first animation frame.

Run `cargo run --example render_previews -- ../../../docs/images` from the display
crate directory to rebuild the previews.

![Overview page](images/display-overview.png)

![Resource grid](images/display-resources.png)

![Alert page](images/display-alert.png)

![Flow page](images/display-flow.png)

Run `scripts/test-display.sh` from the repository root to run the Rust tests.
Use `cloudkey-display --png FILE` to write one PNG. Use
`cloudkey-display --png-dir DIR` to write each active page. Use
`cloudkey-display --frames DIR N` to write N frames of the selected page. The
frame count follows the configured `CLOUDKEY_DISPLAY_FPS` value.
