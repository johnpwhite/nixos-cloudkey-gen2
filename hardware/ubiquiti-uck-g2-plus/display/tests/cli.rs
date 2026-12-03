use std::fs;
use std::ops::Deref;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEMP_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir() -> TempDir {
    let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("cloudkey-display-cli-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    TempDir(path)
}

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cloudkey-display"));
    command.env("CLOUDKEY_DISPLAY_PAGES", "{}");
    command.env(
        "CLOUDKEY_DISPLAY_NIGHT",
        r#"{"start":"00:00","end":"00:00","level":0.25,"blank":false}"#,
    );
    command.env("CLOUDKEY_DISPLAY_DAY_LEVEL", "1");
    command
}

fn flow_page() -> &'static str {
    r#"{"version":1,"title":"Energy","ttl":60,"items":[
      {"label":"Solar","value":"6.2","unit":"kW","icon":"sun"},
      {"label":"House","value":"1.2","unit":"kW","icon":"house"},
      {"label":"Grid","value":"0.0","unit":"kW","icon":"pylon"},
      {"label":"Battery","value":83,"unit":"%","icon":"battery","bar":83}],
      "flows":[{"from":0,"to":1,"level":100}]}"#
}

#[test]
fn png_directory_mode_renders_files_without_a_framebuffer() {
    let root = temp_dir();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    fs::write(page_dir.join("flow.json"), flow_page()).unwrap();
    let output = root.join("preview");
    let status = command()
        .args([
            "--png-dir",
            output.to_str().unwrap(),
            "--page-dir",
            page_dir.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let files: Vec<_> = fs::read_dir(&output)
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        files.len() >= 2,
        "the system page and the JSON page must render"
    );
    for file in files {
        let decoder = png::Decoder::new(fs::File::open(file.path()).unwrap());
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (160, 60));
    }
    let one = root.join("one.png");
    assert!(command()
        .args([
            "--png",
            one.to_str().unwrap(),
            "--page-dir",
            page_dir.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let reader = png::Decoder::new(fs::File::open(one).unwrap())
        .read_info()
        .unwrap();
    assert_eq!((reader.info().width, reader.info().height), (160, 60));
}

#[test]
fn frames_render_a_selected_flow_page_at_the_configured_fps() {
    let root = temp_dir();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    fs::write(page_dir.join("flow.json"), flow_page()).unwrap();
    let output = root.join("frames");
    assert!(command()
        .env("CLOUDKEY_DISPLAY_FPS", "25")
        .args([
            "--frames",
            output.to_str().unwrap(),
            "3",
            "--page-dir",
            page_dir.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let first = fs::read(output.join("0000.png")).unwrap();
    let second = fs::read(output.join("0001.png")).unwrap();
    let third = fs::read(output.join("0002.png")).unwrap();
    assert_ne!(first, second);
    assert_ne!(second, third);
}

#[test]
fn frames_render_the_example_scene_page() {
    let root = temp_dir();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    fs::write(
        page_dir.join("scene.json"),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../examples/scene-page.json"
        )),
    )
    .unwrap();
    let output = root.join("scene-frames");
    assert!(command()
        .env("CLOUDKEY_DISPLAY_FPS", "25")
        .args([
            "--frames",
            output.to_str().unwrap(),
            "30",
            "--page-dir",
            page_dir.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let frames: Vec<_> = (0..30)
        .map(|index| fs::read(output.join(format!("{index:04}.png"))).unwrap())
        .collect();
    assert_ne!(frames[0], frames[25]);
    for frame in frames {
        let reader = png::Decoder::new(frame.as_slice()).read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (160, 60));
    }
}

/// Regression (2 Dec 2026): a service PATH without `sh` made every plug-in fail with
/// "No such file or directory". Plug-ins must start through /bin/sh, not a PATH lookup.
#[test]
fn plugins_run_when_path_has_no_shell() {
    let root = temp_dir();
    let empty_path = root.join("empty-bin");
    fs::create_dir(&empty_path).unwrap();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    let output = root.join("preview");
    let plugins = r#"{"power":{"command":"printf '%s' '{\"version\":1,\"title\":\"Plug\",\"ttl\":30,\"items\":[{\"label\":\"A\",\"value\":\"1\"}]}'","interval":10,"timeout":5}}"#;
    let result = command()
        .env("PATH", &empty_path)
        .env("CLOUDKEY_DISPLAY_PAGES", plugins)
        .args([
            "--png-dir",
            output.to_str().unwrap(),
            "--page-dir",
            page_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "stderr: {stderr}");
    assert!(
        !stderr.contains("plug-in power failed"),
        "plug-in failed without sh on PATH: {stderr}"
    );
    let files = fs::read_dir(&output).unwrap().count();
    assert!(
        files >= 2,
        "the system page and the plug-in page must render"
    );
}

fn assert_empty_plugin_output_has_no_page(plugins: &str) {
    let root = temp_dir();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    let output = root.join("preview");
    let result = command()
        .env("CLOUDKEY_DISPLAY_PAGES", plugins)
        .args([
            "--png-dir",
            output.to_str().unwrap(),
            "--page-dir",
            page_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);

    assert!(result.status.success(), "stderr: {stderr}");
    assert!(stderr.is_empty(), "unexpected output: {stderr}");
    let files: Vec<_> = fs::read_dir(output)
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        files
            .iter()
            .all(|file| !file.file_name().to_string_lossy().contains("plugin_power")),
        "a plug-in page was rendered"
    );
}

#[test]
fn empty_plugin_output_is_silent_and_has_no_page() {
    assert_empty_plugin_output_has_no_page(
        r#"{"power":{"command":"printf ''","interval":10,"timeout":5}}"#,
    );
}

#[test]
fn whitespace_plugin_output_is_silent_and_has_no_page() {
    assert_empty_plugin_output_has_no_page(
        r#"{"power":{"command":"printf ' \\n\\t'","interval":10,"timeout":5}}"#,
    );
}

#[test]
fn failing_plugin_output_is_logged() {
    let root = temp_dir();
    let page_dir = root.join("pages");
    fs::create_dir(&page_dir).unwrap();
    let output = root.join("preview");
    let plugins = r#"{"power":{"command":"exit 1","interval":10,"timeout":5}}"#;
    let result = command()
        .env("CLOUDKEY_DISPLAY_PAGES", plugins)
        .args([
            "--png-dir",
            output.to_str().unwrap(),
            "--page-dir",
            page_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);

    assert!(result.status.success(), "stderr: {stderr}");
    assert!(stderr.contains("plug-in power failed"), "stderr: {stderr}");
}
