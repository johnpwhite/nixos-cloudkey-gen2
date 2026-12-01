use super::*;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(name: &str) -> TempDir {
    let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cloudkey-display-{name}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    TempDir(path)
}

fn make_data(count: usize) -> Value {
    serde_json::json!({
        "version":1, "title":"Sample", "ttl":60,
        "items":(1..=count).map(|n| serde_json::json!({"label":format!("Item {n}"),"value":n*12,"unit":"%"})).collect::<Vec<_>>()
    })
}

fn page(raw: &Value, source: &str, updated: f64) -> Page {
    validate_page(raw, source, updated).unwrap()
}

#[test]
fn renders_system_and_legacy_extra_pages_to_png() {
    let renderer = Renderer::bundled();
    let system = system_page(
        100.0,
        Some("System"),
        Some("connected"),
        Some("2d 04:15"),
        Some("0.12"),
        Some("44.2"),
    );
    let dir = temp_dir("render");
    let extra_path = dir.join("extra");
    fs::write(
        &extra_path,
        "First line\nSecond line\nThird line\nIgnored line\n",
    )
    .unwrap();
    let extra = extra_page(&extra_path, 100.0).unwrap();
    assert_eq!(extra.data.items.len(), 3);
    for (name, frame) in [
        ("system", renderer.render(&system, 0.0)),
        ("extra", renderer.render(&extra, 0.0)),
    ] {
        let path = dir.join(format!("{name}.png"));
        write_png(&path, &frame).unwrap();
        let decoder = png::Decoder::new(File::open(path).unwrap());
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (160, 60));
    }
}

#[test]
fn renders_pages_with_one_to_four_items_to_png() {
    let renderer = Renderer::bundled();
    for count in 1..=4 {
        let parsed = page(&make_data(count), "sample", 100.0);
        let frame = renderer.render(&parsed, 0.0);
        assert_eq!(frame.len(), WIDTH * HEIGHT);
        assert!(frame.iter().any(|pixel| *pixel > 0));
    }
}

#[test]
fn renders_bar_and_alert_page_to_png() {
    let renderer = Renderer::bundled();
    let bar = serde_json::json!({"version":1,"title":"Queue","ttl":60,"items":[{"label":"Queue","value":72,"unit":"%","bar":72,"icon":"battery"}]});
    let alert = serde_json::json!({"version":1,"title":"Attention","ttl":60,"alert":true,"items":[{"label":"Link","value":"offline","icon":"network"}]});
    assert!(renderer
        .render(&page(&bar, "bar", 0.0), 0.0)
        .iter()
        .any(|v| *v > 0));
    let alert_page = page(&alert, "alert", 0.0);
    assert!(alert_page.data.alert);
    let alert_frame = renderer.render(&alert_page, 0.0);
    assert!(alert_frame.iter().any(|v| *v > 0));
    let dir = temp_dir("alert-render");
    let path = dir.join("alert.png");
    write_png(&path, &alert_frame).unwrap();
    let decoder = png::Decoder::new(File::open(path).unwrap());
    let reader = decoder.read_info().unwrap();
    assert_eq!((reader.info().width, reader.info().height), (160, 60));
}

#[test]
fn skips_stale_file_and_renders_the_system_fallback() {
    let dir = temp_dir("stale");
    let path = dir.join("old.json");
    let mut stale = make_data(1);
    stale["ttl"] = serde_json::json!(10);
    fs::write(&path, stale.to_string()).unwrap();
    let old = SystemTime::now().duration_since(UNIX_EPOCH).unwrap() - Duration::from_secs(20);
    filetime_set(&path, old.as_secs() as i64);
    assert!(read_page_file(&path, Some(now_seconds_for_test())).is_none());
    let pages = collect_pages(
        now_seconds_for_test(),
        &dir,
        &[],
        &dir.join("missing-extra"),
    );
    assert_eq!(
        pages
            .iter()
            .map(|p| p.source_id.as_str())
            .collect::<Vec<_>>(),
        vec!["system"]
    );
    assert!(Renderer::bundled()
        .render(&pages[0], 0.0)
        .iter()
        .any(|v| *v > 0));
}

fn now_seconds_for_test() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

fn filetime_set(path: &Path, seconds: i64) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    let times = [libc::timespec {
        tv_sec: seconds as libc::time_t,
        tv_nsec: 0,
    }; 2];
    assert_eq!(
        unsafe { libc::utimensat(libc::AT_FDCWD, name.as_ptr(), times.as_ptr(), 0) },
        0
    );
}

#[test]
fn bad_json_is_skipped_without_crashing_and_fallback_renders() {
    let dir = temp_dir("bad-json");
    fs::write(dir.join("bad.json"), "{not json").unwrap();
    assert!(read_page_file(&dir.join("bad.json"), None).is_none());
    let pages = collect_pages(now_seconds_for_test(), &dir, &[], &dir.join("no-extra"));
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].source_id, "system");
}

#[test]
fn slow_plugin_has_a_timeout_and_does_not_block_polling() {
    let started = Instant::now();
    let config = vec![(
        "slow".into(),
        serde_json::json!({"command":"sleep 5","interval":10,"timeout":0.1}),
    )];
    let mut poller = PluginPoller::new(config);
    poller.poll(1.0);
    assert!(started.elapsed() < Duration::from_millis(200));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) && !poller.jobs.is_empty() {
        thread::sleep(Duration::from_millis(10));
        poller.poll(1.1);
    }
    assert!(poller.jobs.is_empty(), "timed out plug-in did not finish");
    assert!(poller.active_pages(1.1).is_empty());
}

#[test]
fn plugin_pages_keep_configuration_order() {
    let config = vec![
        ("second".into(), Value::Null),
        ("first".into(), Value::Null),
    ];
    let mut poller = PluginPoller::new(config);
    let raw = make_data(1);
    poller
        .pages
        .insert("first".into(), page(&raw, "plugin:first", 0.0));
    poller
        .pages
        .insert("second".into(), page(&raw, "plugin:second", 0.0));
    let active = poller.active_pages(1.0);
    let order: Vec<_> = active.iter().map(|page| page.source_id.as_str()).collect();
    assert_eq!(order, vec!["plugin:second", "plugin:first"]);
}

#[test]
fn rgb565_packs_known_pixels_and_row_padding() {
    let pixels = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)];
    assert_eq!(
        pack_rgb565(&pixels, 4, 1, None).unwrap(),
        [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0xff, 0xff]
    );
    assert_eq!(
        pack_rgb565(&pixels, 4, 1, Some(10)).unwrap(),
        [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0xff, 0xff, 0, 0]
    );
}

#[test]
fn xrgb8888_packs_known_pixels_and_row_padding() {
    let pixels = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)];
    assert_eq!(
        pack_xrgb8888(&pixels, 4, 1, None).unwrap(),
        [0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]
    );
    assert_eq!(
        pack_xrgb8888(&pixels, 4, 1, Some(18)).unwrap(),
        [0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 0, 0]
    );
}

#[test]
fn reads_supported_framebuffer_modes() {
    let dir = temp_dir("framebuffer");
    for (bits, stride) in [(16, 320), (32, 640)] {
        fs::write(dir.join("bits_per_pixel"), bits.to_string()).unwrap();
        fs::write(dir.join("virtual_size"), "160,60").unwrap();
        fs::write(dir.join("stride"), stride.to_string()).unwrap();
        let mode = read_framebuffer_mode(&dir).unwrap();
        assert_eq!(
            (mode.width, mode.height, mode.bits_per_pixel, mode.stride),
            (160, 60, bits, stride as usize)
        );
    }
}

#[test]
fn night_factor_handles_midnight_blank_and_day_levels() {
    assert_eq!(
        night_factor(23, 0, "22:00", "07:00", 0.8, 0.2, false).unwrap(),
        0.2
    );
    assert_eq!(
        night_factor(6, 59, "22:00", "07:00", 0.8, 0.2, false).unwrap(),
        0.2
    );
    assert_eq!(
        night_factor(7, 0, "22:00", "07:00", 0.8, 0.2, false).unwrap(),
        0.8
    );
    assert_eq!(
        night_factor(23, 0, "22:00", "07:00", 0.8, 0.2, true).unwrap(),
        0.0
    );
    let mut pixel = [200];
    apply_brightness(&mut pixel, 0.25);
    assert_eq!(pixel, [50]);
}

#[test]
fn alert_stays_selected_until_its_page_is_gone() {
    let normal = page(&make_data(1), "normal", 100.0);
    let mut raw = make_data(1);
    raw["title"] = Value::String("Alert".into());
    raw["alert"] = Value::Bool(true);
    let alert = page(&raw, "alert", 100.0);
    let mut rotation = PageRotation::default();
    assert_eq!(
        rotation
            .select(&[normal.clone(), alert.clone()], 100.0, 8.0)
            .unwrap()
            .source_id,
        "alert"
    );
    assert_eq!(
        rotation
            .select(&[normal.clone(), alert], 120.0, 8.0)
            .unwrap()
            .source_id,
        "alert"
    );
    assert_eq!(
        rotation.select(&[normal], 121.0, 8.0).unwrap().source_id,
        "normal"
    );
}

#[test]
fn plugin_output_validation_rejects_invalid_json() {
    assert!(parse_plugin_output(b"invalid", "plugin", 100.0).is_err());
    assert!(validate_page(&make_data(5), "five", 100.0).is_err());
    let mut bad = make_data(1);
    bad["ttl"] = Value::String("large".into());
    assert!(validate_page(&bad, "bad-ttl", 100.0).is_err());
    let mut bad = make_data(1);
    bad["items"][0]["value"] = Value::Bool(true);
    assert!(validate_page(&bad, "bad-value", 100.0).is_err());
    assert!(parse_plugin_output(&vec![b' '; MAX_PLUGIN_OUTPUT + 1], "plugin", 100.0).is_err());
}

#[test]
fn unsupported_glyphs_and_control_characters_do_not_break_rendering() {
    let mut raw = make_data(1);
    raw["title"] = Value::String("Status\nunknown".into());
    raw["items"][0]["label"] = Value::String("Line\nname".into());
    raw["items"][0]["value"] = Value::String("ready\u{10ffff}".into());
    let frame = Renderer::bundled().render(&page(&raw, "odd-text", 100.0), 0.0);
    assert!(frame.iter().any(|v| *v > 0));
    raw["title"] = Value::String("x".repeat(257));
    assert!(validate_page(&raw, "too-long", 100.0).is_err());
}

#[test]
fn grid_value_text_does_not_run_into_the_bar() {
    let raw = serde_json::json!({
        "version":1,"title":"Resources","ttl":60,
        "items":[
            {"label":"Memory","value":72,"unit":"%","bar":0},
            {"label":"Queue","value":8},
            {"label":"Temperature","value":41,"unit":"C"},
            {"label":"Services","value":"4 / 4"}
        ]
    });
    let frame = Renderer::bundled().render(&page(&raw, "grid", 0.0), 0.0);
    let cell_height = (HEIGHT - 13) / 2;
    let y = 12 + cell_height - 4;
    let lit: Vec<_> = (4..4 + WIDTH / 2 - 8)
        .filter(|x| frame[y * WIDTH + x] > 0)
        .collect();
    assert!(lit.is_empty(), "value text touches the bar at x={lit:?}");
}

#[test]
fn grid_title_does_not_run_into_the_first_icon() {
    let items = serde_json::json!([
        {"label":"Solar","value":"7.4","unit":"kW","icon":"sun"},
        {"label":"House","value":"1.2","unit":"kW","icon":"house"},
        {"label":"Export","value":"1.2","unit":"kW","icon":"pylon"},
        {"label":"Battery","value":77,"unit":"%","icon":"battery","bar":77}
    ]);
    let mut with =
        serde_json::json!({"version":1,"title":"House power and more","ttl":60,"items":items});
    let first = Renderer::bundled().render(&page(&with, "with", 0.0), 0.0);
    with["title"] = Value::String("x".into());
    let second = Renderer::bundled().render(&page(&with, "without", 0.0), 0.0);
    let icon_x0 = 4 + 60 - 2;
    for x in icon_x0..=4 + 74 {
        for y in 0..26 {
            assert!(
                !(first[y * WIDTH + x] > 0 && second[y * WIDTH + x] == 0),
                "title runs into icon column"
            );
        }
    }
}

#[test]
fn address_prefers_a_network_address_over_a_32_alias() {
    let json = r#"[{"ifname":"lo","addr_info":[{"family":"inet","local":"loopback","prefixlen":8}]},{"ifname":"eth0","addr_info":[{"family":"inet","local":"alias","prefixlen":32},{"family":"inet","local":"primary","prefixlen":24}]}]"#;
    assert_eq!(ipv4_address(Some(json)), "primary");
    let alias =
        r#"[{"ifname":"eth0","addr_info":[{"family":"inet","local":"alias","prefixlen":32}]}]"#;
    assert_eq!(ipv4_address(Some(alias)), "alias");
    assert_eq!(
        ipv4_address_with_override(Some(json), " fixed address "),
        "fixed address"
    );
}

#[test]
fn overlong_address_override_does_not_panic_when_building_system_page() {
    let override_value = "x".repeat(MAX_TEXT_LENGTH + 1);
    let address = ipv4_address_with_override(Some("[]"), &override_value);
    let page = std::panic::catch_unwind(|| {
        system_page(
            100.0,
            Some("System"),
            Some(&address),
            Some("1d 00:00"),
            Some("0"),
            Some("40.0"),
        )
    })
    .expect("system page construction must not panic");
    assert_eq!(
        page.data.items[0].value.as_str().map(str::len),
        Some(MAX_TEXT_LENGTH)
    );
}

#[test]
fn extra_page_lines_get_real_labels() {
    let dir = temp_dir("extra");
    let path = dir.join("extra");
    fs::write(&path, "Battery: OL 100%\nrun 30 min\nok\n").unwrap();
    let parsed = extra_page(&path, 0.0).unwrap();
    let pairs: Vec<_> = parsed
        .data
        .items
        .iter()
        .map(|item| (item.label.as_str(), item.value.as_str().unwrap()))
        .collect();
    assert_eq!(
        pairs,
        vec![("Battery", "OL 100%"), ("run", "30 min"), ("Info", "ok")]
    );
}

#[test]
fn two_item_values_share_one_font_size() {
    let renderer = Renderer::bundled();
    let raw = serde_json::json!({"version":1,"title":"Extra","ttl":60,"items":[
        {"label":"A","value":"OL 100% and more text"},{"label":"B","value":"30 min"}
    ]});
    let frame = renderer.render(&page(&raw, "two", 0.0), 0.0);
    let ink_height = |x0: usize, x1: usize| {
        let rows: Vec<usize> = (26..52)
            .filter(|y| (x0..x1).any(|x| frame[y * WIDTH + x] > 0))
            .collect();
        if rows.is_empty() {
            0
        } else {
            rows[rows.len() - 1] - rows[0]
        }
    };
    assert!((ink_height(4, 76) as i32 - ink_height(84, 156) as i32).abs() <= 2);
    let long_values = ["W".repeat(MAX_TEXT_LENGTH), "M".repeat(MAX_TEXT_LENGTH)];
    let items: Vec<Item> = long_values
        .iter()
        .map(|value| Item {
            label: "Value".into(),
            value: Value::String(value.clone()),
            unit: None,
            icon: None,
            bar: None,
        })
        .collect();
    assert_eq!(shared_two_item_size(&renderer.font, &items), 9);
}

#[test]
fn float_values_use_compact_general_formatting() {
    assert_eq!(format_general_float(1.0), "1");
    assert_eq!(format_general_float(1.23456789), "1.23457");
    assert_eq!(format_general_float(0.00001234567), "1.23457e-05");
    assert_eq!(format_general_float(1_234_567.0), "1.23457e+06");
    assert_eq!(format_general_float(-0.0), "-0");
}

#[test]
fn claim_console_without_a_tty_does_not_fail() {
    assert!(claim_console(&temp_dir("tty").join("missing")).is_none());
}

#[test]
fn console_cleanup_sets_text_mode_through_the_ioctl_seam() {
    let mut mode_seen = None;
    let result = restore_console_with(17, |fd, request, mode| {
        assert_eq!(fd, 17);
        assert_eq!(request, 0x4B3A as libc::Ioctl);
        mode_seen = Some(mode);
        0
    });
    assert_eq!(result, 0);
    assert_eq!(mode_seen, Some(KD_TEXT));
}

#[test]
fn flow_validation_accepts_good_flows_and_rejects_invalid_data() {
    let mut raw = make_data(4);
    raw["flows"] = serde_json::json!([{"from":0,"to":1,"level":40},{"from":0,"to":3,"level":100}]);
    let valid = page(&raw, "flow", 0.0);
    assert_eq!(valid.data.flows.len(), 2);
    raw["flows"][0]["to"] = Value::Number(4.into());
    assert!(validate_page(&raw, "bad-index", 0.0).is_err());
    raw["flows"][0] = serde_json::json!({"from":1,"to":1,"level":40});
    assert!(validate_page(&raw, "same", 0.0).is_err());
    raw["flows"][0] = serde_json::json!({"from":1,"to":2,"level":101});
    assert!(validate_page(&raw, "level", 0.0).is_err());
    raw["items"] = make_data(3)["items"].clone();
    assert!(validate_page(&raw, "three", 0.0).is_err());
    raw["items"] = make_data(4)["items"].clone();
    raw["flows"] = serde_json::json!((0..7)
        .map(|i| serde_json::json!({"from":0,"to":1,"level":i}))
        .collect::<Vec<_>>());
    assert!(validate_page(&raw, "too-many", 0.0).is_err());
}

#[test]
fn flow_lanes_join_the_correct_icon_edges_in_both_directions() {
    let expected = [
        (0, 1, (64, 11), (96, 11)),
        (1, 0, (96, 11), (64, 11)),
        (2, 3, (64, 48), (96, 48)),
        (3, 2, (96, 48), (64, 48)),
        (0, 2, (54, 21), (54, 38)),
        (2, 0, (54, 38), (54, 21)),
        (1, 3, (106, 21), (106, 38)),
        (3, 1, (106, 38), (106, 21)),
        (0, 3, (64, 20), (96, 38)),
        (3, 0, (96, 38), (64, 20)),
        (2, 1, (64, 38), (96, 20)),
        (1, 2, (96, 20), (64, 38)),
    ];
    for (from, to, start, end) in expected {
        assert_eq!(flow_lane(from, to), (start, end));
        let (lane_start, lane_end) = flow_lane(from, to);
        assert!(point_box_distance(lane_start, flow_icon_box(from)) <= 3.0);
        assert!(point_box_distance(lane_end, flow_icon_box(to)) <= 3.0);
    }
}

fn point_box_distance(point: (i32, i32), bounds: (i32, i32, i32, i32)) -> f64 {
    let (x, y) = point;
    let (x0, y0, x1, y1) = bounds;
    let dx = (x0 - x).max(0).max(x - x1);
    let dy = (y0 - y).max(0).max(y - y1);
    ((dx * dx + dy * dy) as f64).sqrt()
}

fn assert_outside_node_boxes(x: i32, y: i32) {
    for index in 0..4 {
        let (x0, y0, x1, y1) = flow_text_box(index);
        assert!(
            !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y),
            "flow pixel enters node value box"
        );
        let (x0, y0, x1, y1) = flow_icon_box(index);
        assert!(
            !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y),
            "flow pixel enters node icon box"
        );
    }
}

#[test]
fn flow_lanes_and_dots_never_enter_node_text_or_icon_boxes() {
    for (from, to) in [(0, 1), (2, 3), (0, 2), (1, 3), (0, 3), (2, 1)] {
        let (start, end) = flow_lane(from, to);
        let mut lane = vec![0; WIDTH * HEIGHT];
        draw_line(&mut lane, start.0, start.1, end.0, end.1, 40, 1);
        for pixel in lane
            .iter()
            .enumerate()
            .filter_map(|(pixel, grey)| (*grey > 0).then_some(pixel))
        {
            assert_outside_node_boxes((pixel % WIDTH) as i32, (pixel / WIDTH) as i32);
        }

        for frame in 0..100 {
            for_each_flow_dot(start, end, 100.0, frame as f64 * 0.04, |x, y| {
                for dot_y in y..=y + 1 {
                    for dot_x in x..=x + 1 {
                        assert_outside_node_boxes(dot_x, dot_y);
                    }
                }
            });
        }
    }
}

#[test]
fn flow_values_use_the_largest_fitting_size_then_ellipsis() {
    let renderer = Renderer::bundled();
    let (size, value) = fit_flow_value(&renderer.font, "6 kW", 42);
    assert_eq!(size, 14);
    assert_eq!(value, "6 kW");

    let (size, value) = fit_flow_value(&renderer.font, "6.2 kW", 42);
    assert_eq!(size, 13);
    assert_eq!(value, "6.2 kW");

    let long = "123456789012345678901234567890 kW";
    let (size, value) = fit_flow_value(&renderer.font, long, 42);
    assert_eq!(size, 10);
    assert!(value.ends_with("..."));
    assert!(text_ink_width(&renderer.font, size as f32, &value) <= 42);
}

#[test]
fn rendered_flow_values_fit_their_ink_boxes_and_survive_burn_in_shifts() {
    let mut raw = make_data(4);
    raw["items"][0]["value"] = Value::String("12.3".into());
    raw["items"][0]["unit"] = Value::String("kW".into());
    raw["items"][1]["value"] = Value::String("12.3".into());
    raw["items"][1]["unit"] = Value::String("kW".into());
    raw["items"][2]["value"] = Value::String("100".into());
    raw["items"][2]["unit"] = Value::String("%".into());
    raw["items"][3]["value"] = Value::String("100".into());
    raw["items"][3]["unit"] = Value::String("%".into());
    raw["flows"] = serde_json::json!([
        {"from":0,"to":1,"level":40},
        {"from":2,"to":3,"level":100}
    ]);
    let parsed = page(&raw, "flow-ink-bounds", 0.0);
    let renderer = Renderer::bundled();
    for item in &parsed.data.items {
        let value = value_text(item);
        let (size, fitted) = fit_flow_value(&renderer.font, &value, 42);
        assert_eq!(fitted, value, "fitting value must not add an ellipsis");
        assert!(text_ink_width(&renderer.font, size as f32, &fitted) <= 42);
    }

    let frame = renderer.render(&parsed, 0.0);
    for y in 0..HEIGHT {
        assert_eq!(frame[y * WIDTH], 0);
        assert_eq!(frame[y * WIDTH + 1], 0);
        assert_eq!(frame[y * WIDTH + 158], 0);
        assert_eq!(frame[y * WIDTH + 159], 0);
    }
    for x in 0..WIDTH {
        assert_eq!(frame[x], 0);
        assert_eq!(frame[WIDTH + x], 0);
        assert_eq!(frame[58 * WIDTH + x], 0);
        assert_eq!(frame[59 * WIDTH + x], 0);
    }

    let original_ink = frame.iter().filter(|pixel| **pixel > 0).count();
    for path_step in 0..BURN_IN_PATH.len() {
        let mut shifted = frame.clone();
        let mut scratch = vec![0; WIDTH * HEIGHT];
        move_for_burn_in_with_scratch(&mut shifted, &mut scratch, (path_step * 30) as f64, 30);
        assert_eq!(
            shifted.iter().filter(|pixel| **pixel > 0).count(),
            original_ink,
            "burn-in shift clipped flow node ink at step {path_step}"
        );
    }
}

#[test]
fn flow_dots_move_between_two_frames_in_the_flow_direction() {
    for (from, to) in [(0, 1), (2, 3), (0, 2), (1, 3), (0, 3), (2, 1)] {
        let (start, end) = flow_lane(from, to);
        let mut first = Vec::new();
        let mut second = Vec::new();
        for_each_flow_dot(start, end, 100.0, 0.0, |x, y| first.push((x, y)));
        for_each_flow_dot(start, end, 100.0, 0.04, |x, y| second.push((x, y)));
        assert!(!first.is_empty());
        assert!(!second.is_empty());
        let movement = (second[0].0 - first[0].0) * (end.0 - start.0)
            + (second[0].1 - first[0].1) * (end.1 - start.1);
        assert!(movement > 0, "dots moved against flow {from} to {to}");
    }
}

#[test]
fn rendered_flow_dots_move_between_two_frames() {
    let mut raw = make_data(4);
    raw["flows"] = serde_json::json!([{"from":0,"to":1,"level":100}]);
    let parsed = page(&raw, "flow", 0.0);
    let renderer = Renderer::bundled();
    let first = renderer.render(&parsed, 0.0);
    let second = renderer.render(&parsed, 0.05);
    assert_ne!(first, second);
    assert!(first.contains(&40));
}

#[test]
fn level_zero_flow_is_not_drawn() {
    let renderer = Renderer::bundled();
    let mut with_flow = make_data(4);
    with_flow["flows"] = serde_json::json!([{"from":0,"to":1,"level":0}]);
    let without_flow = make_data(4);
    assert_eq!(
        renderer.render(&page(&with_flow, "zero", 0.0), 0.0),
        renderer.render(&page(&without_flow, "plain", 0.0), 0.0)
    );
}

#[test]
fn page_without_flows_renders_the_same_at_different_animation_times() {
    let parsed = page(&make_data(4), "plain", 0.0);
    let renderer = Renderer::bundled();
    assert_eq!(
        renderer.render(&parsed, 0.0),
        renderer.render(&parsed, 12.0)
    );
}

#[test]
fn renderer_writes_into_a_reused_frame_buffer() {
    let parsed = page(&make_data(1), "buffer", 0.0);
    let renderer = Renderer::bundled();
    let mut first = vec![0; WIDTH * HEIGHT];
    renderer.render_into(&mut first, &parsed.data, 0.0);
    assert!(first.iter().any(|v| *v > 0));
    let old_pointer = first.as_ptr();
    renderer.render_into(&mut first, &parsed.data, 1.0);
    assert_eq!(first.as_ptr(), old_pointer);
}

#[test]
fn page_validation_keeps_all_version_one_limits() {
    let mut raw = make_data(1);
    raw["version"] = Value::Number(2.into());
    assert!(validate_page(&raw, "version", 0.0).is_err());
    raw["version"] = Value::Number(1.into());
    raw["title"] = Value::String("  ".into());
    assert!(validate_page(&raw, "title", 0.0).is_err());
    raw["title"] = Value::String("x".repeat(MAX_TEXT_LENGTH + 1));
    assert!(validate_page(&raw, "title-length", 0.0).is_err());
    raw["title"] = Value::String("Sample".into());
    raw["ttl"] = Value::Number(0.into());
    assert!(validate_page(&raw, "ttl", 0.0).is_err());
    raw["ttl"] = Value::from(60);
    raw["items"] = serde_json::json!([]);
    assert!(validate_page(&raw, "empty-items", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["label"] = Value::String(" ".into());
    assert!(validate_page(&raw, "empty-label", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["label"] = Value::String("x".repeat(MAX_TEXT_LENGTH + 1));
    assert!(validate_page(&raw, "label-length", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["value"] = Value::String("x".repeat(MAX_TEXT_LENGTH + 1));
    assert!(validate_page(&raw, "value-length", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["unit"] = Value::Number(1.into());
    assert!(validate_page(&raw, "unit-type", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["unit"] = Value::String("u".repeat(MAX_TEXT_LENGTH + 1));
    assert!(validate_page(&raw, "unit-length", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["icon"] = Value::Bool(false);
    assert!(validate_page(&raw, "icon-type", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["icon"] = Value::String("i".repeat(MAX_TEXT_LENGTH + 1));
    assert!(validate_page(&raw, "icon-length", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["items"][0]["bar"] = Value::Bool(true);
    assert!(validate_page(&raw, "bar-type", 0.0).is_err());
    raw["items"][0]["bar"] = Value::from(101);
    assert!(validate_page(&raw, "bar-range", 0.0).is_err());
    raw["items"] = make_data(1)["items"].clone();
    raw["alert"] = Value::String("yes".into());
    assert!(validate_page(&raw, "alert-type", 0.0).is_err());
    let dir = temp_dir("large-page");
    let file = dir.join("large.json");
    fs::write(
        &file,
        format!("{}{}", make_data(1), " ".repeat(MAX_PAGE_BYTES)),
    )
    .unwrap();
    assert!(read_page_file(&file, None).is_none());
    let huge_integer = "9".repeat(MAX_TEXT_LENGTH + 1);
    let raw = format!(
        r#"{{"version":1,"title":"Number","ttl":60,"items":[{{"label":"Value","value":{huge_integer}}}]}}"#
    );
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert!(validate_page(&parsed, "large-integer", 0.0).is_err());
    let long_float = serde_json::json!({"version":1,"title":"Number","ttl":60,"items":[{"label":"Value","value":1e300}]});
    assert!(validate_page(&long_float, "long-float", 0.0).is_ok());
    let huge_ttl = "9".repeat(400);
    let raw = format!(
        r#"{{"version":1,"title":"Number","ttl":{huge_ttl},"items":[{{"label":"Value","value":1}}]}}"#
    );
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert!(validate_page(&parsed, "large-ttl", 0.0).is_err());
}

#[test]
fn rotation_keeps_its_place_when_the_page_order_changes() {
    let a = page(&make_data(1), "a", 0.0);
    let b = page(&make_data(1), "b", 0.0);
    let c = page(&make_data(1), "c", 0.0);
    let mut rotation = PageRotation::default();
    assert_eq!(
        rotation
            .select(&[a.clone(), b.clone(), c.clone()], 10.0, 5.0)
            .unwrap()
            .source_id,
        "a"
    );
    assert_eq!(
        rotation
            .select(&[a.clone(), b.clone(), c.clone()], 15.0, 5.0)
            .unwrap()
            .source_id,
        "b"
    );
    assert_eq!(
        rotation
            .select(&[a.clone(), c.clone()], 20.0, 5.0)
            .unwrap()
            .source_id,
        "c"
    );
}

#[test]
fn burn_in_shift_uses_the_thirty_second_path_step() {
    let mut frame = vec![0; WIDTH * HEIGHT];
    frame[20 * WIDTH + 20] = 255;
    move_for_burn_in(&mut frame, 0.0, 30);
    assert_eq!(frame[20 * WIDTH + 20], 255);
    frame[20 * WIDTH + 20] = 255;
    move_for_burn_in(&mut frame, 30.0, 30);
    assert_eq!(frame[20 * WIDTH + 21], 255);
}
