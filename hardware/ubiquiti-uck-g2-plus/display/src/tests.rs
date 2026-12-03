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
        tv_sec: seconds as _,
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

fn assert_plugin_removes_page_after_no_output(command: &str) {
    let config = vec![(
        "quiet".into(),
        serde_json::json!({"command": command, "interval": 10, "timeout": 1}),
    )];
    let mut poller = PluginPoller::new(config);
    let raw = make_data(1);
    poller
        .pages
        .insert("quiet".into(), page(&raw, "plugin:quiet", 0.0));
    assert_eq!(poller.active_pages(1.0).len(), 1);

    poller.poll(1.0);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !poller.jobs.is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
        poller.poll(1.1);
    }

    assert!(poller.jobs.is_empty(), "plug-in did not finish");
    assert!(poller.active_pages(1.1).is_empty());
}

#[test]
fn plugin_empty_output_removes_the_previous_page() {
    assert_plugin_removes_page_after_no_output("printf ''");
}

#[test]
fn plugin_whitespace_output_removes_the_previous_page() {
    assert_plugin_removes_page_after_no_output("printf ' \\n\\t'");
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

fn empty_scene_page() -> Value {
    serde_json::json!({
        "version": 1,
        "title": "Test scene",
        "ttl": 60,
        "scene": {
            "seed": 5,
            "sprites": [
                {"name": "dot", "rows": ["f"]},
                {"name": "animated", "rows": ["f"], "frames": [["8"]], "fps": 1}
            ],
            "scenes": [{"seconds": 4, "sky": {"fill": 0}, "actors": []}]
        }
    })
}

fn actor_scene(actor: Value) -> Page {
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["actors"] = serde_json::json!([actor]);
    page(&raw, "scene-test", 0.0)
}

fn pixel(frame: &[u8], x: usize, y: usize) -> u8 {
    frame[y * WIDTH + x]
}

#[test]
fn scene_pages_need_no_items_and_use_the_animation_schedule() {
    let parsed = page(&empty_scene_page(), "scene", 0.0);
    assert!(parsed.data.items.is_empty());
    assert!(parsed.has_animation());
    let mut legacy = make_data(1);
    legacy.as_object_mut().unwrap().remove("items");
    assert!(validate_page(&legacy, "legacy", 0.0).is_err());
}

#[test]
fn scene_frames_use_the_existing_brightness_and_burn_in_shift() {
    let page = actor_scene(serde_json::json!({
        "sprite":"dot","x":20,"y":20,"behavior":"still"
    }));
    let renderer = Renderer::bundled();
    let night = serde_json::json!({
        "start":"00:00","end":"00:00","level":0.25,"blank":false
    });
    let first = render_environment_frame(&renderer, &page, 0.0, &night, 0.5, 0.0).unwrap();
    assert_eq!(pixel(&first, 20, 20), 128);
    let shifted = render_environment_frame(&renderer, &page, 30.0, &night, 0.5, 0.0).unwrap();
    assert_eq!(pixel(&shifted, 21, 20), 128);
}

#[test]
fn scene_sprite_validation_rejects_bad_pixels_ragged_rows_and_bad_limits() {
    let mut raw = empty_scene_page();
    raw["scene"]["sprites"][0]["rows"] = serde_json::json!(["f", "ff"]);
    assert!(validate_page(&raw, "ragged", 0.0).is_err());
    raw = empty_scene_page();
    raw["scene"]["sprites"][0]["rows"] = serde_json::json!(["z"]);
    assert!(validate_page(&raw, "character", 0.0).is_err());
    raw = empty_scene_page();
    raw["scene"]["sprites"][0]["rows"] = serde_json::json!(["f".repeat(33)]);
    assert!(validate_page(&raw, "sprite-size", 0.0).is_err());

    raw = empty_scene_page();
    let extra: Vec<Value> = (0..33)
        .map(|index| serde_json::json!({"name":format!("extra-{index}"),"rows":["f"]}))
        .collect();
    raw["scene"]["sprites"] = Value::Array(extra);
    assert!(validate_page(&raw, "sprite-count", 0.0).is_err());

    raw = empty_scene_page();
    raw["scene"]["scenes"] = Value::Array(vec![raw["scene"]["scenes"][0].clone(); 9]);
    assert!(validate_page(&raw, "scene-count", 0.0).is_err());
}

#[test]
fn scene_validation_rejects_unknown_references_bad_behaviors_and_oversized_pages() {
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["actors"] = serde_json::json!([
        {"sprite":"missing","x":0,"y":0,"behavior":"still"}
    ]);
    assert!(validate_page(&raw, "unknown-sprite", 0.0).is_err());
    raw["scene"]["scenes"][0]["actors"] = serde_json::json!([
        {"sprite":"dot","x":0,"y":0,"behavior":"teleport"}
    ]);
    assert!(validate_page(&raw, "bad-behavior", 0.0).is_err());
    raw = empty_scene_page();
    raw["scene"]["scenes"][0]["seconds"] = Value::from(301);
    assert!(validate_page(&raw, "duration", 0.0).is_err());
    raw = empty_scene_page();
    raw["scene"]["scenes"][0]["columns"] = serde_json::json!([
        {"x":0,"y":10,"width":4,"height":8,"value":1000000000}
    ]);
    assert!(validate_page(&raw, "column-value-limit", 0.0).is_err());
    raw["scene"]["scenes"][0]["columns"][0]["value"] = Value::from(-1);
    assert!(validate_page(&raw, "negative-column-value", 0.0).is_err());
    let too_large = vec![b' '; MAX_PLUGIN_OUTPUT + 1];
    assert!(parse_plugin_output(&too_large, "scene", 0.0).is_err());
}

#[test]
fn scene_actor_behaviors_draw_expected_pixels_at_fixed_times() {
    let renderer = Renderer::bundled();

    let still = actor_scene(serde_json::json!({
        "sprite":"dot","x":5,"y":5,"behavior":"still"
    }));
    let first = renderer.render(&still, 0.0);
    let later = renderer.render(&still, 3.0);
    assert_eq!(first, later);
    assert_eq!(pixel(&first, 5, 5), 255);

    let walking = actor_scene(serde_json::json!({
        "sprite":"dot","x":5,"y":5,"behavior":"walk","speed":1,"range":[0,10]
    }));
    let frame = renderer.render(&walking, 1.0);
    assert_eq!(pixel(&frame, 6, 5), 255);
    assert_eq!(pixel(&frame, 5, 5), 0);

    let across = actor_scene(serde_json::json!({
        "sprite":"dot","x":5,"y":5,"behavior":"walk","walk_mode":"across","speed":2
    }));
    assert_eq!(pixel(&renderer.render(&across, 1.0), 7, 5), 255);

    let jumping = actor_scene(serde_json::json!({
        "sprite":"dot","x":5,"y":10,"behavior":"jump","height":4,"period":4
    }));
    assert_eq!(pixel(&renderer.render(&jumping, 2.0), 5, 6), 255);

    let bobbing = actor_scene(serde_json::json!({
        "sprite":"dot","x":5,"y":10,"behavior":"bob","amplitude":2,"period":4
    }));
    assert_eq!(pixel(&renderer.render(&bobbing, 1.0), 5, 8), 255);

    let swinging = actor_scene(serde_json::json!({
        "sprite":"animated","x":5,"y":5,"behavior":"swing"
    }));
    assert_eq!(pixel(&renderer.render(&swinging, 0.0), 5, 5), 255);
    assert_eq!(pixel(&renderer.render(&swinging, 1.0), 5, 5), 136);

    let entering = actor_scene(serde_json::json!({
        "sprite":"dot","x":0,"y":5,"target":4,"speed":2,"duration":2,"behavior":"enter"
    }));
    assert_eq!(pixel(&renderer.render(&entering, 0.0), 0, 5), 0);
    assert_eq!(pixel(&renderer.render(&entering, 1.0), 2, 5), 128);

    let leaving = actor_scene(serde_json::json!({
        "sprite":"dot","x":0,"y":5,"target":4,"speed":2,"duration":2,"behavior":"leave"
    }));
    assert_eq!(pixel(&renderer.render(&leaving, 0.0), 0, 5), 255);
    assert_eq!(pixel(&renderer.render(&leaving, 1.0), 2, 5), 128);
    assert_eq!(pixel(&renderer.render(&leaving, 2.0), 4, 5), 0);
}

#[test]
fn scene_text_effects_and_columns_change_at_the_expected_times() {
    let renderer = Renderer::bundled();
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["texts"] = serde_json::json!([
        {"text":"ALEX","x":5,"y":5,"size":8,"effect":"none"}
    ]);
    let plain = page(&raw, "plain", 0.0);
    assert_eq!(renderer.render(&plain, 0.0), renderer.render(&plain, 3.0));

    raw["scene"]["scenes"][0]["texts"][0]["effect"] = Value::String("slide-in".into());
    raw["scene"]["scenes"][0]["texts"][0]["duration"] = Value::from(1);
    let slide = page(&raw, "slide", 0.0);
    let at_start = renderer.render(&slide, 0.0);
    let at_end = renderer.render(&slide, 1.0);
    assert_ne!(at_start, at_end);
    raw["scene"]["scenes"][0]["texts"][0]["effect"] = Value::String("none".into());
    let fixed = page(&raw, "fixed", 0.0);
    assert_eq!(at_end, renderer.render(&fixed, 1.0));

    raw["scene"]["scenes"][0]["texts"][0]["effect"] = Value::String("blink".into());
    let blink = page(&raw, "blink", 0.0);
    assert!(renderer.render(&blink, 0.0).iter().any(|value| *value > 0));
    assert!(renderer
        .render(&blink, 0.75)
        .iter()
        .all(|value| *value == 0));

    raw["scene"]["scenes"][0]["texts"][0]["effect"] = Value::String("scroll".into());
    raw["scene"]["scenes"][0]["texts"][0]["speed"] = Value::from(12);
    let scroll = page(&raw, "scroll", 0.0);
    assert_ne!(renderer.render(&scroll, 0.0), renderer.render(&scroll, 1.0));

    raw["scene"]["scenes"][0]["texts"][0] = serde_json::json!({
        "value":1200,"x":5,"y":5,"size":8,"effect":"count-up"
    });
    let count_up = page(&raw, "count-up", 0.0);
    let at_zero = renderer.render(&count_up, 0.0);
    let at_full = renderer.render(&count_up, 3.5);
    assert_ne!(at_zero, at_full);
    raw["scene"]["scenes"][0]["texts"][0] = serde_json::json!({
        "text":"0","x":5,"y":5,"size":8,"effect":"none"
    });
    assert_eq!(at_zero, renderer.render(&page(&raw, "zero", 0.0), 0.0));
    raw["scene"]["scenes"][0]["texts"][0] = serde_json::json!({
        "text":"1,050","x":5,"y":5,"size":8,"effect":"none"
    });
    assert_eq!(
        at_full,
        renderer.render(&page(&raw, "fixed-number", 0.0), 3.5)
    );

    raw = empty_scene_page();
    raw["scene"]["sprites"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"name":"cap","rows":["f"]}));
    raw["scene"]["scenes"][0]["columns"] = serde_json::json!([
        {"x":10,"y":10,"width":2,"height":4,"level":15,"top":"cap"}
    ]);
    let column = page(&raw, "column", 0.0);
    let start = renderer.render(&column, 0.0);
    let middle = renderer.render(&column, 2.0);
    let end = renderer.render(&column, 3.9);
    assert_eq!(pixel(&start, 11, 9), 0);
    assert_eq!(pixel(&middle, 10, 8), 255);
    assert_eq!(pixel(&end, 10, 6), 255);
    assert_eq!(pixel(&end, 10, 9), 255);
}

#[test]
fn scene_text_draws_over_columns_and_particles() {
    let renderer = Renderer::bundled();
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["texts"] = serde_json::json!([
        {"text":"ALEX","x":30,"y":20,"size":8,"level":8}
    ]);
    let text_page = page(&raw, "text", 0.0);
    let text_frame = renderer.render(&text_page, 0.0);
    let (index, text_brightness) = text_frame
        .iter()
        .enumerate()
        .max_by_key(|(_, pixel)| *pixel)
        .map(|(index, pixel)| (index, *pixel))
        .expect("text frame has pixels");
    assert!(text_brightness > 0 && text_brightness < 255);
    let x = (index % WIDTH) as i32;
    let y = (index / WIDTH) as i32;

    raw["scene"]["scenes"][0]["columns"] = serde_json::json!([
        {"x":x,"y":y + 2,"width":1,"height":4,"level":0}
    ]);
    let column_page = page(&raw, "text-over-column", 0.0);
    let over_column = renderer.render(&column_page, 2.0);
    assert_eq!(over_column[index], text_frame[index]);

    raw["scene"]["scenes"][0]["columns"] = Value::Array(Vec::new());
    raw["scene"]["scenes"][0]["particles"] = serde_json::json!([
        {"kind":"burst","x":x,"y":y,"rate":1,"lifetime":1,"level":15,"gravity":0}
    ]);
    let particle_page = page(&raw, "text-over-particle", 0.0);
    let over_particle = renderer.render(&particle_page, 0.0);
    assert!(over_particle[index] > 0 && over_particle[index] < 255);
}

#[test]
fn scene_column_label_moves_up_with_its_growing_column() {
    let renderer = Renderer::bundled();
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["seconds"] = Value::from(5);
    raw["scene"]["scenes"][0]["columns"] = serde_json::json!([
        {"x":55,"y":55,"width":30,"height":24,"label":"ALEX","value":1250,"level":0}
    ]);
    let parsed = page(&raw, "column-label", 0.0);
    let start = renderer.render(&parsed, 0.0);
    let end = renderer.render(&parsed, 4.999);
    let first_lit_row = |frame: &[u8]| frame.iter().position(|pixel| *pixel > 0).unwrap() / WIDTH;
    assert_eq!(first_lit_row(&start) - first_lit_row(&end), 24);
    assert_ne!(start, end);
}

#[test]
fn scene_column_value_counts_up_from_zero_with_separators() {
    let renderer = Renderer::bundled();
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["seconds"] = Value::from(5);
    raw["scene"]["scenes"][0]["columns"] = serde_json::json!([
        {"x":50,"y":50,"width":20,"height":1,"value":1250,"level":0}
    ]);
    let column = page(&raw, "column-count", 0.0);
    let zero_x = 60 - (text_width(&renderer.font, 8.0, "0").round() as i32) / 2;
    let full_x = 60 - (text_width(&renderer.font, 8.0, "1,250").round() as i32) / 2;

    raw["scene"]["scenes"][0]["columns"] = Value::Array(Vec::new());
    raw["scene"]["scenes"][0]["texts"] = serde_json::json!([
        {"text":"0","x":zero_x,"y":42,"size":8,"level":15}
    ]);
    let zero = page(&raw, "zero", 0.0);
    assert_eq!(renderer.render(&column, 0.0), renderer.render(&zero, 0.0));

    raw["scene"]["scenes"][0]["texts"][0] = serde_json::json!({
        "text":"1,250","x":full_x,"y":41,"size":8,"level":15
    });
    let full = page(&raw, "full", 0.0);
    assert_eq!(
        renderer.render(&column, 4.999),
        renderer.render(&full, 4.999)
    );
}

#[test]
fn scene_order_particles_and_seed_are_deterministic() {
    let renderer = Renderer::bundled();
    let mut raw = empty_scene_page();
    raw["scene"]["scenes"][0]["sky"]["fill"] = Value::from(1);
    raw["scene"]["scenes"][0]["particles"] = serde_json::json!([
        {"kind":"burst","x":8,"y":8,"rate":12,"lifetime":2,"level":15}
    ]);
    raw["scene"]["scenes"][0]["seconds"] = Value::from(2);
    raw["scene"]["scenes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"seconds":2,"sky":{"fill":3}}));
    let parsed = page(&raw, "random", 0.0);
    let first = renderer.render(&parsed, 0.5);
    assert_eq!(first, renderer.render(&parsed, 0.5));
    assert_ne!(first, renderer.render(&parsed, 1.5));
    assert_eq!(pixel(&renderer.render(&parsed, 2.0), 0, 0), 51);
    assert_eq!(pixel(&renderer.render(&parsed, 4.0), 0, 0), 17);

    raw["scene"]["seed"] = Value::from(6);
    let other_seed = page(&raw, "other-seed", 0.0);
    assert_ne!(first, renderer.render(&other_seed, 0.5));
}

#[test]
fn every_scene_particle_kind_draws_deterministic_pixels() {
    let renderer = Renderer::bundled();
    for kind in ["burst", "rain", "sparkle", "fountain"] {
        let mut raw = empty_scene_page();
        raw["scene"]["scenes"][0]["particles"] = serde_json::json!([{
            "kind":kind,"x":20,"y":20,"width":3,"rate":4,
            "lifetime":2,"level":15,"gravity":8
        }]);
        let parsed = page(&raw, kind, 0.0);
        let frame = renderer.render(&parsed, 0.25);
        assert!(
            frame.iter().any(|value| *value > 0),
            "{kind} drew no pixels"
        );
        assert_eq!(
            frame,
            renderer.render(&parsed, 0.25),
            "{kind} changed at one time"
        );
    }
}

#[test]
fn scene_rendering_benchmark_reports_frames_per_second() {
    let raw: Value =
        serde_json::from_str(include_str!("../../../../examples/scene-page.json")).unwrap();
    let parsed = page(&raw, "benchmark", 0.0);
    let renderer = Renderer::bundled();
    let mut frame = vec![0; WIDTH * HEIGHT];
    let start = std::time::Instant::now();
    let frames = 300usize;
    for index in 0..frames {
        renderer.render_into(&mut frame, &parsed.data, 12.0 + index as f64 / 25.0);
        std::hint::black_box(&frame);
    }
    let elapsed = start.elapsed().as_secs_f64();
    let fps = frames as f64 / elapsed;
    eprintln!(
        "scene benchmark: {fps:.1} frames/s; estimated one-core use at 25 fps: {:.2}%",
        (25.0 / fps) * 100.0
    );
    assert!(fps.is_finite() && fps > 0.0);
}

#[test]
fn scene_text_glyph_cache_stays_stable_after_a_full_loop() {
    let raw: Value =
        serde_json::from_str(include_str!("../../../../examples/scene-page.json")).unwrap();
    let parsed = page(&raw, "glyph-cache", 0.0);
    let renderer = Renderer::bundled();
    let mut frame = vec![0; WIDTH * HEIGHT];
    for index in 0..600 {
        renderer.render_into(&mut frame, &parsed.data, index as f64 / 25.0);
    }
    let warmed = renderer.scene_glyphs.lock().unwrap().len();
    assert!(warmed > 0);

    for index in 600..1200 {
        renderer.render_into(&mut frame, &parsed.data, index as f64 / 25.0);
    }
    assert_eq!(renderer.scene_glyphs.lock().unwrap().len(), warmed);
}
