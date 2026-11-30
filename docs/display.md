# Front display pages

The front display shows graphic pages on its 160 by 60 pixel panel. The
`cloudkey-display` service writes to `/dev/fb0`. It supports 16-bit RGB565 and
32-bit XRGB8888 framebuffers. It reads the pixel depth, virtual size, and row
stride from `/sys/class/graphics/fb0`. The driver rotates the picture, so the
program does not rotate it again.

The service shows a system page with the host name, IPv4 address, uptime, load,
and CPU temperature. It also reads up to three lines from
`/run/cloudkey-display/extra` for existing configurations. It rotates normal
pages every eight seconds by default. A page that has passed its `ttl` is not
shown. An alert page takes priority and stays on screen until it is removed or
expires.

The address on the system page is the first global IPv4 address with a network
prefix, so a /32 alias does not hide the host address. Set
`cloudkey.display.address` to show a fixed text instead. In the extra file, write
a line as `Label: value` to set its label; otherwise the first word is the label.

## Page format

Each plug-in command must print one JSON object to standard output. Programs
can also write JSON files to `/run/cloudkey-display/pages/`. The service reads
each file as a separate page. A file's age starts at its modification time.
For a plug-in page, its age starts when the command succeeds.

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
Each item needs a text `label` and a text or number `value`. `unit` and `icon`
are optional. A `bar` is optional and must be between 0 and 100. The optional
`alert` field must be a boolean. Unknown icon names draw no icon. Supported
icons are `sun`, `house`, `battery`, `grid`, `pylon`, `thermometer`, `network`,
and `clock`.

The renderer ignores invalid JSON and invalid pages. It limits each plug-in to
its configured timeout. A failed command does not stop the display loop. The
last good page stays available until its TTL expires.

## NixOS options

`cloudkey.display.enable` stays enabled by default. Add named plug-ins with
`cloudkey.display.pages`. Each plug-in has a shell `command`, an `interval` in
seconds, and an optional `timeout` in seconds. The default interval is 10
seconds. The default timeout is 5 seconds.

```nix
cloudkey.display = {
  rotateSeconds = 8;
  dayLevel = 1.0;
  night = {
    start = "22:00";
    end = "07:00";
    level = 0.25;
    blank = false;
  };
};
```

Night times use the system's local time. If the start time is later than the
end time, the night period crosses midnight. `night.blank = true` turns the
panel off during that period. Day and night levels range from 0.0 to 1.0. Set
`cloudkey.display.fontPath` to use a TrueType font. Otherwise, the program uses
Pillow's built-in font.

The example plug-in in `examples/display-json-page.py` fetches a page from a
JSON URL. The matching NixOS module is in `examples/display-pages.nix`.

## Layout and care

One item uses a large value. Two items use two columns. Three or four items use
a compact grid. The renderer draws icons and bars with Pillow primitives. It
moves the complete image by up to two pixels in a slow cycle to reduce static
pixel use. It applies the day or night brightness before it writes a frame.

The renderer puts tty 1 in graphics mode (the `KDSETMODE` ioctl), so the
framebuffer console draws no text or cursor over the pages. Before the
service starts, boot messages show in a small font. The renderer writes a
frame only when it changed, and it waits for `/dev/fb0` when the display
driver loads late. Only root can write page files.
The service keeps the tty 1 login prompt disabled.

## Previews

These previews use generic sample values. They do not include live system
details.

![Overview page](images/display-overview.png)

![Resource grid](images/display-resources.png)

![Alert page](images/display-alert.png)

Run `scripts/test-display.sh` from the repository root to run the display
tests in the Python container.
