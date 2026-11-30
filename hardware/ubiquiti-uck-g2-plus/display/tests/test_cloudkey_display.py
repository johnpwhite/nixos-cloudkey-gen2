import datetime as dt
import json
import os
import pathlib
import time

import pytest
from PIL import Image

from cloudkey_display import (
    PageRotation,
    PluginPoller,
    apply_brightness,
    collect_pages,
    extra_page,
    main,
    night_factor,
    pack_rgb565,
    pack_xrgb8888,
    parse_plugin_output,
    read_page_file,
    read_framebuffer_mode,
    render_page,
    system_page,
    validate_page,
)


def make_page(count=1, **page_options):
    data = {
        "version": 1,
        "title": "Sample",
        "ttl": 60,
        "items": [
            {"label": f"Item {index}", "value": index * 12, "unit": "%"}
            for index in range(1, count + 1)
        ],
    }
    data.update(page_options)
    return data


def save_frame(page, folder, name):
    path = folder / f"{name}.png"
    render_page(page).save(path)
    with Image.open(path) as image:
        assert image.size == (160, 60)
    return path


def test_renders_system_and_legacy_extra_pages_to_png(tmp_path):
    system = system_page(
        now=100,
        hostname="System",
        address="connected",
        uptime="2d 04:15",
        load="0.12",
        temperature="44.2",
    )
    extra_file = tmp_path / "extra"
    extra_file.write_text("First line\nSecond line\nThird line\nIgnored line\n", encoding="utf-8")
    extra = extra_page(extra_file, now=100)

    assert extra is not None
    save_frame(system, tmp_path, "system")
    save_frame(extra, tmp_path, "extra")
    assert len(extra.data["items"]) == 3


@pytest.mark.parametrize("count", [1, 2, 3, 4])
def test_renders_pages_with_one_to_four_items_to_png(tmp_path, count):
    save_frame(validate_page(make_page(count), "sample", 100), tmp_path, f"items-{count}")


def test_renders_bar_and_alert_page_to_png(tmp_path):
    bar_page = make_page(1, items=[{"label": "Queue", "value": 72, "unit": "%", "bar": 72, "icon": "battery"}])
    alert_page = make_page(1, title="Attention", alert=True, items=[{"label": "Link", "value": "offline", "icon": "network"}])
    save_frame(validate_page(bar_page, "bar", 100), tmp_path, "bar")
    save_frame(validate_page(alert_page, "alert", 100), tmp_path, "alert")


def test_skips_stale_file_and_renders_the_system_fallback(tmp_path):
    stale_file = tmp_path / "old.json"
    stale_file.write_text(json.dumps(make_page(1, ttl=10)), encoding="utf-8")
    old_time = time.time() - 20
    stale_file.touch()
    os.utime(stale_file, (old_time, old_time))

    assert read_page_file(stale_file, now=time.time()) is None
    pages = collect_pages(time.time(), tmp_path, extra_file=tmp_path / "missing-extra")
    assert [page.source_id for page in pages] == ["system"]
    save_frame(pages[0], tmp_path, "stale-fallback")


def test_bad_json_is_skipped_without_crashing_and_fallback_renders(tmp_path):
    bad_file = tmp_path / "bad.json"
    bad_file.write_text("{not json", encoding="utf-8")

    assert read_page_file(bad_file, now=time.time()) is None
    pages = collect_pages(time.time(), tmp_path, extra_file=tmp_path / "missing-extra")
    assert len(pages) == 1 and pages[0].source_id == "system"
    save_frame(pages[0], tmp_path, "bad-json-fallback")


def test_slow_plugin_has_a_timeout_and_does_not_block_polling(tmp_path):
    poller = PluginPoller({"slow": {"command": "sleep 5", "interval": 10, "timeout": 0.1}})
    started = time.monotonic()
    try:
        poller.poll(started)
        assert time.monotonic() - started < 0.2
        with pytest.raises(TimeoutError):
            poller.jobs["slow"].result(timeout=2)
        fallback = system_page(now=100, hostname="System", address="connected", uptime="1d", load="0", temperature="40")
        save_frame(fallback, tmp_path, "slow-plugin-fallback")
    finally:
        poller.close()


def test_rgb565_packs_known_pixels_and_row_padding():
    image = Image.new("RGB", (4, 1))
    image.putdata([(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)])

    assert pack_rgb565(image) == bytes.fromhex("00 f8 e0 07 1f 00 ff ff")
    assert pack_rgb565(image, stride=10) == bytes.fromhex("00 f8 e0 07 1f 00 ff ff 00 00")


def test_xrgb8888_packs_known_pixels_and_row_padding():
    image = Image.new("RGB", (4, 1))
    image.putdata([(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)])

    assert pack_xrgb8888(image) == bytes.fromhex(
        "00 00 ff 00 00 ff 00 00 ff 00 00 00 ff ff ff 00"
    )
    assert pack_xrgb8888(image, stride=18) == bytes.fromhex(
        "00 00 ff 00 00 ff 00 00 ff 00 00 00 ff ff ff 00 00 00"
    )


@pytest.mark.parametrize("bits,stride", [(16, 320), (32, 640)])
def test_reads_supported_framebuffer_modes(tmp_path, bits, stride):
    (tmp_path / "bits_per_pixel").write_text(str(bits), encoding="ascii")
    (tmp_path / "virtual_size").write_text("160,60", encoding="ascii")
    (tmp_path / "stride").write_text(str(stride), encoding="ascii")

    mode = read_framebuffer_mode(tmp_path)

    assert (mode.width, mode.height, mode.bits_per_pixel, mode.stride) == (160, 60, bits, stride)


def test_night_factor_handles_midnight_blank_and_day_levels():
    assert night_factor(dt.datetime(2026, 1, 1, 23, 0), "22:00", "07:00", 0.8, 0.2) == 0.2
    assert night_factor(dt.datetime(2026, 1, 2, 6, 59), "22:00", "07:00", 0.8, 0.2) == 0.2
    assert night_factor(dt.datetime(2026, 1, 2, 7, 0), "22:00", "07:00", 0.8, 0.2) == 0.8
    assert night_factor(dt.datetime(2026, 1, 1, 23, 0), "22:00", "07:00", 0.8, 0.2, blank=True) == 0.0

    frame = Image.new("L", (1, 1), 200)
    assert apply_brightness(frame, 0.25).getpixel((0, 0)) == 50


def test_alert_stays_selected_until_its_page_is_gone():
    rotation = PageRotation()
    normal = validate_page(make_page(1), "normal", 100)
    alert = validate_page(make_page(1, title="Alert", alert=True), "alert", 100)

    assert rotation.select([normal, alert], 100, 8).source_id == "alert"
    assert rotation.select([normal, alert], 120, 8).source_id == "alert"
    assert rotation.select([normal], 121, 8).source_id == "normal"


def test_plugin_output_validation_rejects_invalid_json():
    with pytest.raises(json.JSONDecodeError):
        parse_plugin_output(b"invalid", "plugin", 100)

    with pytest.raises(ValueError):
        parse_plugin_output(json.dumps(make_page(5)).encode(), "plugin", 100)

    with pytest.raises(ValueError):
        validate_page(make_page(1, ttl=10**400), "large-ttl", 100)
    with pytest.raises(ValueError):
        validate_page(make_page(1, items=[{"label": "Large", "value": 10**400}]), "large-value", 100)


def test_unsupported_glyphs_and_control_characters_do_not_break_rendering(tmp_path):
    page = make_page(
        1,
        title="Status\n\ud800",
        items=[{"label": "Line\nname", "value": "ready\ud800"}],
    )
    save_frame(validate_page(page, "odd-text", 100), tmp_path, "odd-text")

    page["title"] = "x" * 257
    with pytest.raises(ValueError):
        validate_page(page, "too-long", 100)


def test_png_directory_mode_renders_files_without_a_framebuffer(tmp_path, monkeypatch):
    page_dir = tmp_path / "pages"
    page_dir.mkdir()
    (page_dir / "sample.json").write_text(json.dumps(make_page(2)), encoding="utf-8")
    output_dir = tmp_path / "preview"
    monkeypatch.setenv("CLOUDKEY_DISPLAY_PAGES", "{}")
    monkeypatch.setenv("CLOUDKEY_DISPLAY_NIGHT", '{"start":"22:00","end":"07:00","level":0.25,"blank":false}')

    assert main(["--png-dir", str(output_dir), "--page-dir", str(page_dir)]) == 0
    output_files = sorted(output_dir.glob("*.png"))
    assert len(output_files) == 2
    for output_file in output_files:
        with Image.open(output_file) as image:
            assert image.size == (160, 60)

    single_frame = tmp_path / "one.png"
    assert main(["--png", str(single_frame), "--page-dir", str(page_dir)]) == 0
    with Image.open(single_frame) as image:
        assert image.size == (160, 60)


def test_grid_value_text_does_not_run_into_the_bar():
    """Regression: in the 4-item grid a long value overlapped its bar."""
    import cloudkey_display

    page = {
        "version": 1,
        "title": "Resources",
        "ttl": 60,
        "items": [
            {"label": "Memory", "value": 72, "unit": "%", "bar": 0},
            {"label": "Queue", "value": 8},
            {"label": "Temperature", "value": 41, "unit": "C"},
            {"label": "Services", "value": "4 / 4"},
        ],
    }
    image = render_page(page)
    cell_height = (cloudkey_display.HEIGHT - 13) // 2
    x0, x1 = 4, 4 + cloudkey_display.WIDTH // 2 - 8
    gap_row = 12 + cell_height - 4  # the row just above the bar's top line
    lit = [x for x in range(x0, x1 + 1) if image.getpixel((x, gap_row)) > 0]
    assert lit == [], f"value text touches the bar at x={lit[:5]}"


def test_grid_title_does_not_run_into_the_first_icon():
    """Regression (issue #5): in the 4-item grid a long title ran into the
    top-left item's icon."""
    import cloudkey_display

    items = [
        {"label": "Solar", "value": "7.4", "unit": "kW", "icon": "sun"},
        {"label": "House", "value": "1.2", "unit": "kW", "icon": "house"},
        {"label": "Export", "value": "1.2", "unit": "kW", "icon": "pylon"},
        {"label": "Battery", "value": 77, "unit": "%", "icon": "battery", "bar": 77},
    ]
    with_title = render_page({"version": 1, "title": "House power and more", "ttl": 60, "items": items})
    without_title = render_page({"version": 1, "title": "x", "ttl": 60, "items": items})
    # The title must end before the column of the first icon (x 62..78):
    # no pixel that the title adds in that column, in the title rows or below.
    icon_x0 = 4 + 60 - 2
    extra = [
        (x, y)
        for x in range(icon_x0, 4 + 74 + 1)
        for y in range(0, 26)
        if with_title.getpixel((x, y)) > 0 and without_title.getpixel((x, y)) == 0
    ]
    assert extra == [], f"title runs into the icon column at {extra[:5]}"
    assert cloudkey_display.WIDTH == 160


def test_address_prefers_a_network_address_over_a_32_alias(monkeypatch):
    """Regression (issue #7): a /32 service alias listed first was shown
    instead of the host's own address."""
    import cloudkey_display

    monkeypatch.delenv("CLOUDKEY_DISPLAY_ADDRESS", raising=False)
    ip_json = json.dumps([
        {"ifname": "lo", "addr_info": [{"family": "inet", "local": "127.0.0.1", "prefixlen": 8}]},
        {"ifname": "eth0", "addr_info": [
            {"family": "inet", "local": "10.0.0.3", "prefixlen": 32},
            {"family": "inet", "local": "10.0.0.236", "prefixlen": 24},
        ]},
    ])
    assert cloudkey_display.ipv4_address(ip_json) == "10.0.0.236"
    only_alias = json.dumps([{"ifname": "eth0", "addr_info": [{"family": "inet", "local": "10.0.0.3", "prefixlen": 32}]}])
    assert cloudkey_display.ipv4_address(only_alias) == "10.0.0.3"
    monkeypatch.setenv("CLOUDKEY_DISPLAY_ADDRESS", "10.9.9.9")
    assert cloudkey_display.ipv4_address(ip_json) == "10.9.9.9"


def test_extra_page_lines_get_real_labels(tmp_path):
    """Regression (issue #7): extra lines showed the labels Line 1, Line 2."""
    path = tmp_path / "extra"
    path.write_text("Battery: OL 100%\nrun 30 min\nok\n", encoding="utf-8")
    page = extra_page(path, now=0)
    assert page is not None
    assert [(i["label"], i["value"]) for i in page.data["items"]] == [
        ("Battery", "OL 100%"), ("run", "30 min"), ("Info", "ok"),
    ]


def test_two_item_values_share_one_font_size():
    """Regression (issue #7): each value was sized alone, so a short and a
    long value had different text heights."""
    page = {"version": 1, "title": "Extra", "ttl": 60, "items": [
        {"label": "A", "value": "OL 100% and more text"},
        {"label": "B", "value": "30 min"},
    ]}
    image = render_page(page)

    def ink_height(x0, x1):
        rows = [y for y in range(26, 52) if any(image.getpixel((x, y)) > 0 for x in range(x0, x1))]
        return max(rows) - min(rows) if rows else 0

    left, right = ink_height(4, 76), ink_height(84, 156)
    assert abs(left - right) <= 2, f"value heights differ: {left} vs {right}"


def test_claim_console_without_a_tty_does_not_fail(tmp_path):
    import cloudkey_display

    assert cloudkey_display.claim_console(str(tmp_path / "no-such-tty")) is None
