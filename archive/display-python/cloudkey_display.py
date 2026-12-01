#!/usr/bin/env python3
"""Render rotating status pages on the front framebuffer."""

from __future__ import annotations

import argparse
import concurrent.futures
import datetime as dt
import fcntl
import json
import math
import mmap
import os
import pathlib
import signal
import socket
import struct
import subprocess
import sys
import time
from dataclasses import dataclass
from typing import Any

from PIL import Image, ImageDraw, ImageFont


WIDTH = 160
HEIGHT = 60
DEFAULT_PAGE_DIR = pathlib.Path("/run/cloudkey-display/pages")
EXTRA_FILE = pathlib.Path("/run/cloudkey-display/extra")
DEFAULT_PLUGIN_TIMEOUT = 5
MAX_PLUGIN_OUTPUT = 65536
MAX_PAGE_BYTES = 65536
MAX_TEXT_LENGTH = 256
ICON_NAMES = {"sun", "house", "battery", "grid", "pylon", "thermometer", "network", "clock"}


@dataclass(frozen=True)
class Page:
    source_id: str
    data: dict[str, Any]
    updated_at: float

    def is_fresh(self, now: float) -> bool:
        return now - self.updated_at <= self.data["ttl"]


@dataclass(frozen=True)
class FramebufferMode:
    width: int
    height: int
    bits_per_pixel: int
    stride: int


def validate_page(value: Any, source_id: str, updated_at: float) -> Page:
    """Validate one version 1 page and return a safe copy."""
    if not isinstance(value, dict) or value.get("version") != 1:
        raise ValueError("page must be a version 1 JSON object")
    title = value.get("title")
    ttl = value.get("ttl")
    items = value.get("items")
    if not isinstance(title, str) or not title.strip():
        raise ValueError("page title must be a non-empty string")
    if len(title) > MAX_TEXT_LENGTH:
        raise ValueError("page title is too long")
    ttl_number = _finite_float(ttl)
    if isinstance(ttl, bool) or not isinstance(ttl, (int, float)) or ttl_number is None or ttl_number <= 0:
        raise ValueError("page ttl must be a positive finite number")
    if not isinstance(items, list) or not 1 <= len(items) <= 4:
        raise ValueError("page items must contain one to four entries")

    clean_items: list[dict[str, Any]] = []
    for item in items:
        if not isinstance(item, dict):
            raise ValueError("each page item must be an object")
        label = item.get("label")
        item_value = item.get("value")
        if not isinstance(label, str) or not label.strip():
            raise ValueError("each item label must be a non-empty string")
        if len(label) > MAX_TEXT_LENGTH:
            raise ValueError("item label is too long")
        if isinstance(item_value, bool) or not isinstance(item_value, (str, int, float)):
            raise ValueError("each item value must be a string or number")
        if isinstance(item_value, float) and not math.isfinite(item_value):
            raise ValueError("item values must be finite")
        if isinstance(item_value, str) and len(item_value) > MAX_TEXT_LENGTH:
            raise ValueError("item value is too long")
        if isinstance(item_value, int) and len(str(item_value)) > MAX_TEXT_LENGTH:
            raise ValueError("item value is too long")
        clean: dict[str, Any] = {"label": label, "value": item_value}
        for key in ("unit", "icon"):
            if key in item:
                if not isinstance(item[key], str):
                    raise ValueError(f"item {key} must be a string")
                if len(item[key]) > MAX_TEXT_LENGTH:
                    raise ValueError(f"item {key} is too long")
                clean[key] = item[key]
        if "bar" in item:
            bar = item["bar"]
            bar_number = _finite_float(bar)
            if isinstance(bar, bool) or not isinstance(bar, (int, float)) or bar_number is None or not 0 <= bar_number <= 100:
                raise ValueError("item bar must be a number from 0 to 100")
            clean["bar"] = bar_number
        clean_items.append(clean)

    alert = value.get("alert", False)
    if not isinstance(alert, bool):
        raise ValueError("page alert must be a boolean")
    return Page(
        source_id=source_id,
        data={"version": 1, "title": title, "ttl": ttl_number, "items": clean_items, "alert": alert},
        updated_at=updated_at,
    )


def _finite_float(value: Any) -> float | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except OverflowError:
        return None
    return number if math.isfinite(number) else None


def read_page_file(path: pathlib.Path, now: float | None = None) -> Page | None:
    """Read one page file. Return None for stale or invalid input."""
    try:
        stat = path.stat()
        if stat.st_size > MAX_PAGE_BYTES:
            return None
        updated_at = stat.st_mtime
        raw = json.loads(path.read_text(encoding="utf-8"))
        page = validate_page(raw, f"file:{path}", updated_at)
        if now is not None and not page.is_fresh(now):
            return None
        return page
    except (OSError, UnicodeError, json.JSONDecodeError, ValueError, TypeError):
        return None


def parse_plugin_output(output: bytes, source_id: str, updated_at: float | None = None) -> Page:
    if len(output) > MAX_PLUGIN_OUTPUT:
        raise ValueError("plug-in output is too large")
    value = json.loads(output.decode("utf-8"))
    return validate_page(value, source_id, time.time() if updated_at is None else updated_at)


def run_plugin(command: str, timeout: float, source_id: str = "plugin") -> Page:
    """Run a plug-in command and stop its process group at the timeout."""
    process = subprocess.Popen(
        command,
        shell=True,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    try:
        stdout, _ = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        process.communicate()
        raise TimeoutError(f"plug-in {source_id} exceeded its {timeout:g}s timeout") from exc
    if process.returncode != 0:
        raise RuntimeError(f"plug-in {source_id} exited with status {process.returncode}")
    return parse_plugin_output(stdout, source_id)


class PluginPoller:
    """Poll independent plug-ins without blocking the display loop."""

    def __init__(self, configuration: dict[str, Any]):
        self.configuration = configuration
        self.executor = concurrent.futures.ThreadPoolExecutor(max_workers=max(1, len(configuration)))
        self.jobs: dict[str, concurrent.futures.Future[Page]] = {}
        self.next_run: dict[str, float] = {name: 0.0 for name in configuration}
        self.pages: dict[str, Page] = {}

    def poll(self, now: float) -> None:
        for name, job in list(self.jobs.items()):
            if not job.done():
                continue
            del self.jobs[name]
            try:
                self.pages[name] = job.result()
            except Exception as exc:  # Keep the last good page until its TTL expires.
                print(f"cloudkey-display: plug-in {name} failed: {exc}", file=sys.stderr)

        for name, options in self.configuration.items():
            if name in self.jobs or now < self.next_run[name]:
                continue
            command = options.get("command")
            timeout = options.get("timeout", DEFAULT_PLUGIN_TIMEOUT)
            if not isinstance(command, str) or not command.strip():
                print(f"cloudkey-display: plug-in {name} has no command", file=sys.stderr)
                self.next_run[name] = now + max(1, _positive_number(options.get("interval"), 10))
                continue
            if not _positive_number(timeout, DEFAULT_PLUGIN_TIMEOUT):
                timeout = DEFAULT_PLUGIN_TIMEOUT
            interval = _positive_number(options.get("interval"), 10)
            self.next_run[name] = now + interval
            self.jobs[name] = self.executor.submit(run_plugin, command, timeout, f"plugin:{name}")

    def active_pages(self, now: float) -> list[Page]:
        return [page for page in self.pages.values() if page.is_fresh(now)]

    def close(self) -> None:
        self.executor.shutdown(wait=False, cancel_futures=True)


def _positive_number(value: Any, default: float) -> float:
    number = _finite_float(value)
    if number is None or number <= 0:
        return default
    return number


def ipv4_address(ip_json: str | None = None) -> str:
    """Return the address to show: CLOUDKEY_DISPLAY_ADDRESS if set; else the
    first global IPv4 address with a network prefix (shorter than /32), so a
    /32 alias added for a service does not hide the host's own address
    (issue #7); else the first global address; else the ioctl fallback."""
    override = os.environ.get("CLOUDKEY_DISPLAY_ADDRESS", "").strip()
    if override:
        return override
    if ip_json is None:
        try:
            ip_json = subprocess.run(
                ["ip", "-j", "-4", "addr", "show", "scope", "global"],
                capture_output=True, text=True, timeout=2, check=True,
            ).stdout
        except (OSError, subprocess.SubprocessError):
            ip_json = ""
    try:
        addresses = [
            (info["local"], int(info.get("prefixlen", 32)))
            for interface in json.loads(ip_json or "[]")
            if interface.get("ifname") != "lo"
            for info in interface.get("addr_info", [])
            if info.get("family") == "inet" and info.get("local")
        ]
    except (ValueError, TypeError, KeyError, AttributeError):
        addresses = []
    for address, prefix in addresses:
        if prefix < 32:
            return address
    if addresses:
        return addresses[0][0]
    return _ioctl_ipv4_address()


def _ioctl_ipv4_address() -> str:
    """Return an IPv4 address from the first non-loopback interface."""
    try:
        import fcntl

        with open("/proc/net/dev", encoding="ascii") as stream:
            interfaces = [line.split(":", 1)[0].strip() for line in stream.readlines()[2:] if ":" in line]
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            for interface in sorted(name for name in interfaces if name != "lo"):
                request = struct.pack("256s", interface.encode("ascii")[:15])
                try:
                    result = fcntl.ioctl(sock.fileno(), 0x8915, request)
                    address = socket.inet_ntoa(result[20:24])
                    if address and not address.startswith("127."):
                        return address
                except OSError:
                    continue
        finally:
            sock.close()
    except (OSError, ImportError):
        pass
    return "no address"


def system_page(
    now: float | None = None,
    hostname: str | None = None,
    address: str | None = None,
    uptime: str | None = None,
    load: str | None = None,
    temperature: str | None = None,
) -> Page:
    """Build the four-item system page. Parameters support deterministic previews."""
    timestamp = time.time() if now is None else now
    if hostname is None:
        hostname = socket.gethostname() or "System"
    if address is None:
        address = ipv4_address()
    if uptime is None:
        try:
            seconds = float(pathlib.Path("/proc/uptime").read_text(encoding="ascii").split()[0])
            days = int(seconds // 86400)
            hours = int(seconds % 86400 // 3600)
            minutes = int(seconds % 3600 // 60)
            uptime = f"{days}d {hours:02d}:{minutes:02d}"
        except (OSError, ValueError, IndexError):
            uptime = "unknown"
    if load is None:
        try:
            load = pathlib.Path("/proc/loadavg").read_text(encoding="ascii").split()[0]
        except (OSError, IndexError):
            load = "unknown"
    if temperature is None:
        try:
            raw_temp = float(pathlib.Path("/sys/class/thermal/thermal_zone0/temp").read_text(encoding="ascii").strip())
            temperature = f"{raw_temp / 1000:.1f}"
        except (OSError, ValueError):
            temperature = "unknown"
    return validate_page(
        {
            "version": 1,
            "title": hostname,
            "ttl": 5,
            "items": [
                {"label": "IP", "value": address, "icon": "network"},
                {"label": "UP", "value": uptime, "icon": "clock"},
                {"label": "LOAD", "value": load},
                {"label": "CPU", "value": temperature, "unit": "C", "icon": "thermometer"},
            ],
        },
        "system",
        timestamp,
    )


def _extra_item(line: str) -> dict[str, str]:
    """Label and value for one line of the legacy extra file (issue #7):
    "Label: value" gives that label; else the first word is the label and
    the rest the value; a single word is the value under "Info"."""
    text = line.strip()[:256]
    if ": " in text:
        label, value = text.split(": ", 1)
        if label.strip() and value.strip():
            return {"label": label.strip(), "value": value.strip()}
    words = text.split(None, 1)
    if len(words) == 2:
        return {"label": words[0], "value": words[1]}
    return {"label": "Info", "value": text}


def extra_page(path: pathlib.Path = EXTRA_FILE, now: float | None = None) -> Page | None:
    """Show up to three lines from the legacy extra status file."""
    try:
        lines = path.read_text(encoding="utf-8").splitlines()[:3]
    except (OSError, UnicodeError):
        return None
    items = [_extra_item(line) for line in lines if line.strip()]
    if not items:
        return None
    return validate_page(
        {"version": 1, "title": "Extra", "ttl": 5, "items": items},
        "extra",
        time.time() if now is None else now,
    )


def collect_pages(
    now: float,
    page_dir: pathlib.Path = DEFAULT_PAGE_DIR,
    plugin_pages: list[Page] | None = None,
    extra_file: pathlib.Path = EXTRA_FILE,
) -> list[Page]:
    pages = [system_page(now)]
    legacy = extra_page(extra_file, now)
    if legacy is not None:
        pages.append(legacy)
    if plugin_pages:
        pages.extend(plugin_pages)
    try:
        files = sorted(page_dir.glob("*.json"))
    except OSError:
        files = []
    for path in files:
        page = read_page_file(path, now)
        if page is not None:
            pages.append(page)
    return [page for page in pages if page.is_fresh(now)]


def _font(size: int, font_path: str | None = None) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    return ImageFont.truetype(font_path, size) if font_path else ImageFont.load_default(size=size)


def _text_width(draw: ImageDraw.ImageDraw, text: str, font: ImageFont.ImageFont) -> int:
    box = draw.textbbox((0, 0), text, font=font)
    return box[2] - box[0]


def _fit_text(draw: ImageDraw.ImageDraw, text: str, font: ImageFont.ImageFont, max_width: int) -> str:
    if max_width <= 0:
        return ""
    if _text_width(draw, text, font) <= max_width:
        return text
    trimmed = text
    while trimmed and _text_width(draw, trimmed + "...", font) > max_width:
        trimmed = trimmed[:-1]
    return (trimmed + "...") if trimmed else ""


def _value_text(item: dict[str, Any]) -> str:
    value = item["value"]
    if isinstance(value, float):
        value = f"{value:g}"
    text = str(value)
    unit = item.get("unit", "")
    return _safe_display_text(f"{text} {unit}" if unit else text)


def _safe_display_text(value: str) -> str:
    """Keep a bad glyph or control character from stopping a display frame."""
    return "".join(character if 32 <= ord(character) <= 126 else "?" for character in value)


def _draw_icon(draw: ImageDraw.ImageDraw, name: str | None, box: tuple[int, int, int, int], bar: Any = None) -> None:
    if not name or name not in ICON_NAMES:
        return
    x0, y0, x1, y1 = box
    width = max(1, x1 - x0)
    height = max(1, y1 - y0)
    white = 255
    center_x = (x0 + x1) // 2
    center_y = (y0 + y1) // 2
    radius = max(2, min(width, height) // 4)
    if name == "sun":
        draw.ellipse((center_x - radius, center_y - radius, center_x + radius, center_y + radius), outline=white, width=1)
        for direction_x, direction_y in ((0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)):
            start = (center_x + direction_x * (radius + 2), center_y + direction_y * (radius + 2))
            end = (center_x + direction_x * max(radius + 4, width // 2), center_y + direction_y * max(radius + 4, height // 2))
            draw.line((start, end), fill=white, width=1)
    elif name == "house":
        left, right = x0 + 1, x1 - 1
        top, bottom = y0 + height // 2, y1 - 1
        draw.line(((left, top), (center_x, y0 + 1), (right, top), (right, bottom), (left, bottom), (left, top)), fill=white, width=1)
        draw.rectangle((center_x - 2, bottom - 5, center_x + 2, bottom), outline=white, width=1)
    elif name == "battery":
        left, top, right, bottom = x0 + 1, y0 + 2, x1 - 3, y1 - 2
        draw.rectangle((left, top, right, bottom), outline=white, width=1)
        draw.rectangle((right + 1, center_y - 2, x1 - 1, center_y + 2), fill=white)
        level = bar if isinstance(bar, (int, float)) and not isinstance(bar, bool) else 50
        fill_width = int(max(0, min(100, level)) / 100 * max(0, right - left - 2))
        if fill_width:
            draw.rectangle((left + 2, top + 2, left + 1 + fill_width, bottom - 2), fill=white)
    elif name in ("grid", "pylon"):
        top, bottom = y0 + 1, y1 - 1
        draw.line(((center_x, top), (center_x, bottom)), fill=white, width=1)
        for offset in (height // 3, height // 2):
            y = y0 + offset
            draw.line(((x0 + 2, y), (x1 - 2, y)), fill=white, width=1)
            draw.line(((x0 + 2, y), (center_x, top)), fill=white, width=1)
            draw.line(((x1 - 2, y), (center_x, top)), fill=white, width=1)
        draw.line(((x0 + 3, bottom), (x1 - 3, bottom)), fill=white, width=1)
    elif name == "thermometer":
        stem_x = center_x
        draw.rounded_rectangle((stem_x - 2, y0 + 1, stem_x + 2, y1 - 4), radius=2, outline=white, width=1)
        draw.line(((stem_x, y0 + 4), (stem_x, y1 - 5)), fill=white, width=1)
        draw.ellipse((stem_x - 4, y1 - 8, stem_x + 4, y1), outline=white, width=1)
        draw.ellipse((stem_x - 2, y1 - 6, stem_x + 2, y1 - 2), fill=white)
    elif name == "network":
        nodes = ((x0 + 3, center_y), (x1 - 3, y0 + 3), (x1 - 3, y1 - 3))
        draw.line((nodes[0], nodes[1]), fill=white, width=1)
        draw.line((nodes[0], nodes[2]), fill=white, width=1)
        for node_x, node_y in nodes:
            draw.ellipse((node_x - 2, node_y - 2, node_x + 2, node_y + 2), fill=white)
    elif name == "clock":
        draw.ellipse((x0 + 1, y0 + 1, x1 - 1, y1 - 1), outline=white, width=1)
        draw.line(((center_x, center_y), (center_x, y0 + 3)), fill=white, width=1)
        draw.line(((center_x, center_y), (x1 - 4, center_y + 2)), fill=white, width=1)


def _draw_bar(draw: ImageDraw.ImageDraw, item: dict[str, Any], box: tuple[int, int, int, int]) -> None:
    if "bar" not in item:
        return
    x0, y0, x1, y1 = box
    draw.rectangle((x0, y0, x1, y1), outline=180, width=1)
    fill_right = x0 + 1 + int((x1 - x0 - 1) * item["bar"] / 100)
    if fill_right > x0 + 1:
        draw.rectangle((x0 + 1, y0 + 1, min(x1 - 1, fill_right), y1 - 1), fill=255)


def render_page(page: Page | dict[str, Any], font_path: str | None = None) -> Image.Image:
    """Render a page on a 160x60 greyscale canvas."""
    data = page.data if isinstance(page, Page) else validate_page(page, "render", time.time()).data
    image = Image.new("L", (WIDTH, HEIGHT), 0)
    draw = ImageDraw.Draw(image)
    title_font = _font(10, font_path)
    items = data["items"]
    # In the grid (3-4 items) the top-row icons start just below the title:
    # end the title before the first of them (issue #5).
    title_width = WIDTH - 8
    if len(items) >= 3:
        for column, item in enumerate(items[:2]):
            if item.get("icon"):
                title_width = column * (WIDTH // 2) + 4 + 60 - 4 - 4
                break
    title = _fit_text(draw, _safe_display_text(data["title"]), title_font, title_width)
    draw.text((4, 1), title, fill=255, font=title_font)

    if len(items) == 1:
        item = items[0]
        label_font = _font(9, font_path)
        draw.text((4, 13), _fit_text(draw, _safe_display_text(item["label"]), label_font, 112), fill=200, font=label_font)
        icon_box = (137, 15, 157, 35)
        _draw_icon(draw, item.get("icon"), icon_box, item.get("bar"))
        available = 128 if item.get("icon") else WIDTH - 8
        value = _value_text(item)
        value_font = _font(26, font_path)
        for size in range(26, 11, -1):
            value_font = _font(size, font_path)
            if _text_width(draw, value, value_font) <= available:
                break
        draw.text((4, 25), _fit_text(draw, value, value_font, available), fill=255, font=value_font)
        _draw_bar(draw, item, (4, 53, 155, 58))
        return image

    if len(items) == 2:
        cell_width = WIDTH // 2
        # One font size for both values (issue #7): the largest that fits both.
        shared = 16
        for item in items:
            for size in range(shared, 9, -1):
                shared = size
                if _text_width(draw, _value_text(item), _font(size, font_path)) <= cell_width - 10:
                    break
        for index, item in enumerate(items):
            x = index * cell_width + 4
            icon_box = (x + 55, 17, x + 72, 34)
            _draw_icon(draw, item.get("icon"), icon_box, item.get("bar"))
            label_font = _font(9, font_path)
            draw.text((x, 14), _fit_text(draw, _safe_display_text(item["label"]), label_font, 65), fill=200, font=label_font)
            value = _value_text(item)
            value_font = _font(shared, font_path)
            draw.text((x, 29), _fit_text(draw, value, value_font, cell_width - 10), fill=255, font=value_font)
            _draw_bar(draw, item, (x, 52, x + cell_width - 8, 58))
        return image

    cell_width = WIDTH // 2
    cell_height = (HEIGHT - 13) // 2
    for index, item in enumerate(items):
        column = index % 2
        row = index // 2
        x = column * cell_width + 4
        y = 12 + row * cell_height
        icon_box = (x + 60, y + 1, x + 74, y + 13)
        _draw_icon(draw, item.get("icon"), icon_box, item.get("bar"))
        label_font = _font(8, font_path)
        draw.text((x, y), _fit_text(draw, _safe_display_text(item["label"]), label_font, 55), fill=200, font=label_font)
        value = _value_text(item)
        # A bar takes the bottom 3 pixels of the cell: use a smaller value
        # font so the text does not run into it.
        largest = 10 if "bar" in item else 12
        value_font = _font(largest, font_path)
        for size in range(largest, 7, -1):
            value_font = _font(size, font_path)
            if _text_width(draw, value, value_font) <= cell_width - 15:
                break
        draw.text((x, y + 9), _fit_text(draw, value, value_font, cell_width - 15), fill=255, font=value_font)
        _draw_bar(draw, item, (x, y + cell_height - 3, x + cell_width - 8, y + cell_height - 1))
    return image


def night_factor(
    now: dt.datetime,
    start: str,
    end: str,
    day_level: float = 1.0,
    night_level: float = 0.25,
    blank: bool = False,
) -> float:
    """Return the brightness factor for local wall-clock time."""
    start_time = _parse_hhmm(start)
    end_time = _parse_hhmm(end)
    current = now.hour * 60 + now.minute
    start_minute = start_time.hour * 60 + start_time.minute
    end_minute = end_time.hour * 60 + end_time.minute
    if start_minute == end_minute:
        is_night = False
    elif start_minute < end_minute:
        is_night = start_minute <= current < end_minute
    else:
        is_night = current >= start_minute or current < end_minute
    if is_night:
        return 0.0 if blank else max(0.0, min(1.0, night_level))
    return max(0.0, min(1.0, day_level))


def _parse_hhmm(value: str) -> dt.time:
    try:
        return dt.datetime.strptime(value, "%H:%M").time()
    except (TypeError, ValueError) as exc:
        raise ValueError(f"invalid local time {value!r}; expected HH:MM") from exc


def apply_brightness(image: Image.Image, factor: float) -> Image.Image:
    factor = max(0.0, min(1.0, factor))
    return image.point(lambda grey: int(grey * factor + 0.5))


_BURN_IN_PATH = (
    (0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (1, 2), (0, 2), (-1, 2), (-2, 2),
    (-2, 1), (-2, 0), (-2, -1), (-2, -2), (-1, -2), (0, -2), (1, -2), (2, -2),
    (1, -1), (0, -1), (-1, -1), (-1, 0),
)


def move_for_burn_in(image: Image.Image, now: float, step_seconds: int = 30) -> Image.Image:
    dx, dy = _BURN_IN_PATH[int(now // step_seconds) % len(_BURN_IN_PATH)]
    shifted = Image.new(image.mode, image.size, 0)
    shifted.paste(image, (dx, dy))
    return shifted


def read_framebuffer_mode(sysfs: pathlib.Path = pathlib.Path("/sys/class/graphics/fb0")) -> FramebufferMode:
    bits = int((sysfs / "bits_per_pixel").read_text(encoding="ascii").strip())
    virtual_width, virtual_height = (int(part) for part in (sysfs / "virtual_size").read_text(encoding="ascii").strip().split(",", 1))
    if bits not in (16, 32):
        raise ValueError(f"unsupported framebuffer depth: {bits} bpp")
    try:
        stride = int((sysfs / "stride").read_text(encoding="ascii").strip())
    except OSError:
        stride = virtual_width * (bits // 8)
    if virtual_width < 1 or virtual_height < 1 or stride < virtual_width * (bits // 8):
        raise ValueError("invalid framebuffer dimensions or stride")
    return FramebufferMode(virtual_width, virtual_height, bits, stride)


def _rgb_pixels(image: Image.Image) -> Image.Image:
    return image.convert("RGB")


def pack_rgb565(image: Image.Image, stride: int | None = None) -> bytes:
    """Pack RGB pixels as little-endian RGB565, with optional row padding."""
    rgb = _rgb_pixels(image)
    row_bytes = rgb.width * 2
    stride = row_bytes if stride is None else stride
    if stride < row_bytes:
        raise ValueError("RGB565 stride is too small")
    packed = bytearray(stride * rgb.height)
    pixels = rgb.tobytes()
    for index in range(rgb.width * rgb.height):
        red, green, blue = pixels[index * 3 : index * 3 + 3]
        pixel = ((red * 31 // 255) << 11) | ((green * 63 // 255) << 5) | (blue * 31 // 255)
        y, x = divmod(index, rgb.width)
        struct.pack_into("<H", packed, y * stride + x * 2, pixel)
    return bytes(packed)


def pack_xrgb8888(image: Image.Image, stride: int | None = None) -> bytes:
    """Pack RGB pixels as little-endian XRGB8888 with a zero X byte."""
    rgb = _rgb_pixels(image)
    row_bytes = rgb.width * 4
    stride = row_bytes if stride is None else stride
    if stride < row_bytes:
        raise ValueError("XRGB8888 stride is too small")
    packed = bytearray(stride * rgb.height)
    pixels = rgb.tobytes()
    for index in range(rgb.width * rgb.height):
        red, green, blue = pixels[index * 3 : index * 3 + 3]
        y, x = divmod(index, rgb.width)
        offset = y * stride + x * 4
        packed[offset : offset + 4] = bytes((blue, green, red, 0))
    return bytes(packed)


def pack_frame(image: Image.Image, mode: FramebufferMode) -> bytes:
    if image.size != (mode.width, mode.height):
        image = image.resize((mode.width, mode.height))
    if mode.bits_per_pixel == 16:
        return pack_rgb565(image, mode.stride)
    if mode.bits_per_pixel == 32:
        return pack_xrgb8888(image, mode.stride)
    raise ValueError(f"unsupported framebuffer depth: {mode.bits_per_pixel} bpp")


def write_framebuffer(image: Image.Image, device: pathlib.Path = pathlib.Path("/dev/fb0"), sysfs: pathlib.Path = pathlib.Path("/sys/class/graphics/fb0")) -> None:
    mode = read_framebuffer_mode(sysfs)
    data = pack_frame(image, mode)
    descriptor = os.open(device, os.O_RDWR)
    try:
        with mmap.mmap(descriptor, len(data), access=mmap.ACCESS_WRITE) as framebuffer:
            framebuffer[: len(data)] = data
    finally:
        os.close(descriptor)


KDSETMODE = 0x4B3A
KD_GRAPHICS = 0x01


def claim_console(tty: str = "/dev/tty1") -> int | None:
    """Put the virtual terminal on the display in graphics mode.

    In graphics mode the framebuffer console does not draw text or a cursor
    over the pages. The descriptor stays open while the program runs.
    """
    try:
        descriptor = os.open(tty, os.O_RDWR | os.O_NOCTTY)
    except OSError as exc:
        print(f"cloudkey-display: cannot open {tty}: {exc}", file=sys.stderr)
        return None
    try:
        fcntl.ioctl(descriptor, KDSETMODE, KD_GRAPHICS)
    except OSError as exc:
        print(f"cloudkey-display: cannot set {tty} to graphics mode: {exc}", file=sys.stderr)
    return descriptor


class PageRotation:
    def __init__(self) -> None:
        self.current: str | None = None
        self.alert: str | None = None
        self.next_change = 0.0
        self.last_order: list[str] = []

    def select(self, pages: list[Page], now: float, rotate_seconds: float) -> Page:
        if not pages:
            raise ValueError("at least one page is required")
        order = [page.source_id for page in pages]
        page_by_id = {page.source_id: page for page in pages}
        alerts = [page for page in pages if page.data.get("alert")]
        if alerts:
            if self.alert in {page.source_id for page in alerts}:
                selected = page_by_id[self.alert]
            else:
                selected = alerts[0]
            self.alert = selected.source_id
            self.current = selected.source_id
            self.last_order = order
            return selected

        if self.alert is not None:
            self.alert = None
            self.current = None
            self.next_change = 0.0

        if self.current in page_by_id and now < self.next_change:
            self.last_order = order
            return page_by_id[self.current]

        if self.current in order:
            start = (order.index(self.current) + 1) % len(order)
        elif self.current in self.last_order:
            old_index = self.last_order.index(self.current)
            next_previous = self.last_order[(old_index + 1) % len(self.last_order)]
            start = order.index(next_previous) if next_previous in order else 0
        else:
            start = 0
        selected = pages[start]
        self.current = selected.source_id
        self.next_change = now + rotate_seconds
        self.last_order = order
        return selected


def _read_environment() -> tuple[dict[str, Any], dict[str, Any], float, float, str | None]:
    try:
        plugins = json.loads(os.environ.get("CLOUDKEY_DISPLAY_PAGES", "{}"))
        night = json.loads(os.environ.get("CLOUDKEY_DISPLAY_NIGHT", "{}"))
        if not isinstance(plugins, dict) or not isinstance(night, dict):
            raise ValueError("display configuration must be JSON objects")
    except (json.JSONDecodeError, ValueError) as exc:
        raise ValueError(f"invalid display environment configuration: {exc}") from exc
    rotate_seconds = _positive_number(os.environ.get("CLOUDKEY_DISPLAY_ROTATE_SECONDS", "8"), 8)
    day_level = _bounded_number(os.environ.get("CLOUDKEY_DISPLAY_DAY_LEVEL", "1"), 1)
    font_path = os.environ.get("CLOUDKEY_DISPLAY_FONT") or None
    return plugins, night, rotate_seconds, day_level, font_path


def _bounded_number(value: Any, default: float) -> float:
    try:
        number = float(value)
    except (TypeError, ValueError, OverflowError):
        return default
    return max(0.0, min(1.0, number)) if math.isfinite(number) else default


def _render_environment_frame(pages: list[Page], now: float, night: dict[str, Any], day_level: float, font_path: str | None) -> Image.Image:
    selected = PageRotation().select(pages, now, 8)
    image = render_page(selected, font_path)
    local_now = dt.datetime.now().astimezone()
    factor = night_factor(
        local_now,
        str(night.get("start", "22:00")),
        str(night.get("end", "07:00")),
        day_level,
        _bounded_number(night.get("level", 0.25), 0.25),
        bool(night.get("blank", False)),
    )
    return move_for_burn_in(apply_brightness(image, factor), now)


def run_plugins_once(configuration: dict[str, Any]) -> list[Page]:
    """Run configured plug-ins once for PNG preview and one-cycle modes."""
    pages = []
    for name, options in configuration.items():
        if not isinstance(options, dict):
            print(f"cloudkey-display: plug-in {name} configuration is invalid", file=sys.stderr)
            continue
        command = options.get("command")
        timeout = _positive_number(options.get("timeout"), DEFAULT_PLUGIN_TIMEOUT)
        if not isinstance(command, str) or not command.strip():
            print(f"cloudkey-display: plug-in {name} has no command", file=sys.stderr)
            continue
        try:
            pages.append(run_plugin(command, timeout, f"plugin:{name}"))
        except Exception as exc:
            print(f"cloudkey-display: plug-in {name} failed: {exc}", file=sys.stderr)
    return pages


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    output = parser.add_mutually_exclusive_group()
    output.add_argument("--png", metavar="FILE", help="render the first active page to PNG and exit")
    output.add_argument("--png-dir", metavar="DIR", help="render every active page to numbered PNG files and exit")
    parser.add_argument("--once", action="store_true", help="show each active page once, then exit")
    parser.add_argument("--page-dir", type=pathlib.Path, default=pathlib.Path(os.environ.get("CLOUDKEY_DISPLAY_PAGE_DIR", DEFAULT_PAGE_DIR)))
    parser.add_argument("--font", help="optional TrueType font path")
    args = parser.parse_args(argv)

    try:
        plugins, night, rotate_seconds, day_level, env_font = _read_environment()
        font_path = args.font or env_font
        now = time.time()
        plugin_pages = run_plugins_once(plugins) if args.png or args.png_dir or args.once else []
        pages = collect_pages(now, args.page_dir, plugin_pages)
        if args.png:
            _render_environment_frame(pages, now, night, day_level, font_path).save(args.png)
            return 0
        if args.png_dir:
            output_dir = pathlib.Path(args.png_dir)
            output_dir.mkdir(parents=True, exist_ok=True)
            for index, page in enumerate(pages, 1):
                _render_environment_frame([page], now, night, day_level, font_path).save(
                    output_dir / f"{index:02d}-{_safe_name(page.source_id)}.png"
                )
            return 0

        console = claim_console()
        poller = PluginPoller(plugins)
        rotation = PageRotation()
        last_frame: bytes | None = None
        waiting_for_framebuffer = False
        try:
            if args.once:
                cycle_pages = pages
                for index, page in enumerate(cycle_pages):
                    image = _render_environment_frame([page], time.time(), night, day_level, font_path)
                    write_framebuffer(image)
                    if index + 1 < len(cycle_pages):
                        time.sleep(rotate_seconds)
                return 0
            while True:
                now = time.time()
                poller.poll(now)
                pages = collect_pages(now, args.page_dir, poller.active_pages(now))
                selected = rotation.select(pages, now, rotate_seconds)
                image = render_page(selected, font_path)
                local_now = dt.datetime.now().astimezone()
                factor = night_factor(
                    local_now,
                    str(night.get("start", "22:00")),
                    str(night.get("end", "07:00")),
                    day_level,
                    _bounded_number(night.get("level", 0.25), 0.25),
                    bool(night.get("blank", False)),
                )
                frame = move_for_burn_in(apply_brightness(image, factor), now)
                # Write only a changed frame: each write packs every pixel and
                # sends the whole screen over SPI.
                key = frame.tobytes()
                if key != last_frame:
                    try:
                        write_framebuffer(frame)
                        last_frame = key
                        waiting_for_framebuffer = False
                    except OSError as exc:
                        # The display driver can load after this service
                        # starts. Wait for it instead of exiting.
                        if not waiting_for_framebuffer:
                            print(f"cloudkey-display: waiting for the framebuffer: {exc}", file=sys.stderr)
                            waiting_for_framebuffer = True
                        last_frame = None
                        time.sleep(4)
                time.sleep(1)
        finally:
            poller.close()
            if console is not None:
                os.close(console)
    except (OSError, ValueError, RuntimeError, TimeoutError) as exc:
        print(f"cloudkey-display: {exc}", file=sys.stderr)
        return 1


def _safe_name(value: str) -> str:
    return "".join(character if character.isalnum() or character in "-_" else "_" for character in value)[:48] or "page"


if __name__ == "__main__":
    raise SystemExit(main())
