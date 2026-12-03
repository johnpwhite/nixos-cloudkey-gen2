//! Small grayscale display renderer and page-source logic.

use fontdue::{Font, FontSettings};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::net::Ipv4Addr;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod scene;

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 60;
pub const DEFAULT_PAGE_DIR: &str = "/run/cloudkey-display/pages";
pub const EXTRA_FILE: &str = "/run/cloudkey-display/extra";
pub const DEFAULT_PLUGIN_TIMEOUT: f64 = 5.0;
pub const MAX_DISPLAY_FPS: f64 = 239.0;
pub const MAX_PLUGIN_OUTPUT: usize = 65_536;
pub const MAX_PAGE_BYTES: usize = 65_536;
pub const MAX_TEXT_LENGTH: usize = 256;
const DEFAULT_FONT: &[u8] = include_bytes!("../fonts/Aileron-Regular.otf");
const MAX_SCENE_GLYPHS: usize = 512;

pub type DisplayEnvironment = (Vec<(String, Value)>, Value, f64, f64, f64, Option<String>);

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub value: Value,
    pub unit: Option<String>,
    pub icon: Option<String>,
    pub bar: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub from: usize,
    pub to: usize,
    pub level: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageData {
    pub title: String,
    pub ttl: f64,
    pub items: Vec<Item>,
    pub alert: bool,
    pub flows: Vec<Flow>,
    pub(crate) scene: Option<scene::ScenePage>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub source_id: String,
    pub data: PageData,
    pub updated_at: f64,
}

impl Page {
    pub fn is_fresh(&self, now: f64) -> bool {
        now - self.updated_at <= self.data.ttl
    }

    pub fn has_active_flow(&self) -> bool {
        self.data.flows.iter().any(|flow| flow.level > 0.0)
    }

    pub fn has_animation(&self) -> bool {
        self.has_active_flow() || self.data.scene.is_some()
    }

    pub fn is_scene(&self) -> bool {
        self.data.scene.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramebufferMode {
    pub width: usize,
    pub height: usize,
    pub bits_per_pixel: u32,
    pub stride: usize,
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}

fn value_text_length(value: &Value) -> Option<usize> {
    match value {
        Value::String(s) => Some(s.chars().count()),
        Value::Number(n) if n.is_f64() => Some(0),
        Value::Number(n) => Some(n.to_string().chars().count()),
        _ => None,
    }
}

fn format_general_float(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }

    let exponent = value.abs().log10().floor() as i32;
    if !(-4..6).contains(&exponent) {
        let scientific = format!("{value:.5e}");
        let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
        let mantissa = trim_float_zeros(mantissa);
        let exponent = exponent.parse::<i32>().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", exponent.abs())
    } else {
        let decimals = (5 - exponent).max(0) as usize;
        trim_float_zeros(&format!("{:.*}", decimals, value))
    }
}

fn trim_float_zeros(text: &str) -> String {
    if !text.contains('.') {
        return text.into();
    }
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".into()
    } else {
        trimmed.into()
    }
}

/// Validate a version 1 page and retain only fields used by the renderer.
pub fn validate_page(
    value: &Value,
    source_id: impl Into<String>,
    updated_at: f64,
) -> Result<Page, String> {
    let object = value
        .as_object()
        .ok_or("page must be a version 1 JSON object")?;
    if number(
        object
            .get("version")
            .ok_or("page must be a version 1 JSON object")?,
    ) != Some(1.0)
    {
        return Err("page must be a version 1 JSON object".into());
    }
    let title = object
        .get("title")
        .and_then(Value::as_str)
        .ok_or("page title must be a non-empty string")?;
    if title.trim().is_empty() {
        return Err("page title must be a non-empty string".into());
    }
    if title.chars().count() > MAX_TEXT_LENGTH {
        return Err("page title is too long".into());
    }
    let ttl = object
        .get("ttl")
        .and_then(number)
        .filter(|n| *n > 0.0)
        .ok_or("page ttl must be a positive finite number")?;
    let scene = object.get("scene").map(scene::parse_scene).transpose()?;
    let raw_items = object.get("items").and_then(Value::as_array);
    if object.contains_key("items") && raw_items.is_none() {
        return Err("page items must be an array".into());
    }
    let raw_items = raw_items.map(Vec::as_slice).unwrap_or(&[]);
    if scene.is_none() && !(1..=4).contains(&raw_items.len()) {
        return Err("page items must contain one to four entries".into());
    }
    if scene.is_some() && raw_items.len() > 4 {
        return Err("scene pages may contain at most four items".into());
    }
    let mut items = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        let item = raw.as_object().ok_or("each page item must be an object")?;
        let label = item
            .get("label")
            .and_then(Value::as_str)
            .ok_or("each item label must be a non-empty string")?;
        if label.trim().is_empty() {
            return Err("each item label must be a non-empty string".into());
        }
        if label.chars().count() > MAX_TEXT_LENGTH {
            return Err("item label is too long".into());
        }
        let raw_value = item
            .get("value")
            .ok_or("each item value must be a string or number")?;
        if value_text_length(raw_value).is_none()
            || matches!(raw_value, Value::Number(_) if number(raw_value).is_none())
        {
            return Err("each item value must be a finite string or number".into());
        }
        if value_text_length(raw_value).unwrap_or(0) > MAX_TEXT_LENGTH {
            return Err("item value is too long".into());
        }
        let optional_text = |key: &str| -> Result<Option<String>, String> {
            match item.get(key) {
                None => Ok(None),
                Some(Value::String(text)) if text.chars().count() <= MAX_TEXT_LENGTH => {
                    Ok(Some(text.clone()))
                }
                Some(Value::String(_)) => Err(format!("item {key} is too long")),
                Some(_) => Err(format!("item {key} must be a string")),
            }
        };
        let bar = match item.get("bar") {
            None => None,
            Some(raw_bar) => {
                let n = number(raw_bar)
                    .filter(|n| (0.0..=100.0).contains(n))
                    .ok_or("item bar must be a number from 0 to 100")?;
                Some(n)
            }
        };
        items.push(Item {
            label: label.into(),
            value: raw_value.clone(),
            unit: optional_text("unit")?,
            icon: optional_text("icon")?,
            bar,
        });
    }
    let alert = match object.get("alert") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("page alert must be a boolean".into()),
    };
    let mut flows = Vec::new();
    if let Some(raw_flows) = object.get("flows") {
        if scene.is_some() {
            return Err("scene pages cannot use flows".into());
        }
        if items.len() != 4 {
            return Err("flows require exactly four items".into());
        }
        let entries = raw_flows.as_array().ok_or("flows must be an array")?;
        if entries.len() > 6 {
            return Err("flows may contain at most six entries".into());
        }
        for raw in entries {
            let flow = raw.as_object().ok_or("each flow must be an object")?;
            let index = |key: &str| -> Result<usize, String> {
                flow.get(key)
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .filter(|n| *n <= 3)
                    .ok_or_else(|| format!("flow {key} must be an item index from 0 to 3"))
            };
            let from = index("from")?;
            let to = index("to")?;
            if from == to {
                return Err("flow from and to must be different".into());
            }
            let level = flow
                .get("level")
                .and_then(number)
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or("flow level must be a number from 0 to 100")?;
            flows.push(Flow { from, to, level });
        }
    }
    Ok(Page {
        source_id: source_id.into(),
        data: PageData {
            title: title.into(),
            ttl,
            items,
            alert,
            flows,
            scene,
        },
        updated_at,
    })
}

pub fn read_page_file(path: &Path, now: Option<f64>) -> Option<Page> {
    let metadata = fs::metadata(path).ok()?;
    if metadata.len() > MAX_PAGE_BYTES as u64 {
        return None;
    }
    let updated_at = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    let bytes = fs::read(path).ok()?;
    if bytes.len() > MAX_PAGE_BYTES {
        return None;
    }
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let page = validate_page(&value, format!("file:{}", path.display()), updated_at).ok()?;
    if now.is_some_and(|at| !page.is_fresh(at)) {
        return None;
    }
    Some(page)
}

pub fn parse_plugin_output(
    output: &[u8],
    source_id: &str,
    updated_at: f64,
) -> Result<Page, String> {
    if output.len() > MAX_PLUGIN_OUTPUT {
        return Err("plug-in output is too large".into());
    }
    let value: Value = serde_json::from_slice(output).map_err(|e| e.to_string())?;
    validate_page(&value, source_id, updated_at)
}

/// Run a shell plug-in in its own process group and kill the group at timeout.
pub fn run_plugin(command: &str, timeout: f64, source_id: &str) -> Result<Option<Page>, String> {
    use std::os::unix::process::CommandExt;
    // Absolute path: a service PATH may hold no shell (NixOS units do not).
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or("plug-in stdout was not captured")?;
    let reader: JoinHandle<std::io::Result<Vec<u8>>> = thread::spawn(move || {
        let mut limited = stdout.take((MAX_PLUGIN_OUTPUT + 1) as u64);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let timeout = if timeout.is_finite() && timeout > 0.0 {
        timeout
    } else {
        DEFAULT_PLUGIN_TIMEOUT
    };
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.001));
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().map_err(|e| e.to_string())?;
        }
        if let Some(child_status) = status.as_ref() {
            if reader.is_finished() {
                let output = reader
                    .join()
                    .map_err(|_| "plug-in output reader failed")?
                    .map_err(|e| e.to_string())?;
                if output.len() > MAX_PLUGIN_OUTPUT {
                    return Err("plug-in output is too large".into());
                }
                if !child_status.success() {
                    return Err(format!(
                        "plug-in {source_id} exited with status {child_status}"
                    ));
                }
                if output.iter().all(|byte| byte.is_ascii_whitespace()) {
                    return Ok(None);
                }
                return parse_plugin_output(
                    &output,
                    source_id,
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64(),
                )
                .map(Some);
            }
        }
        if Instant::now() >= deadline {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            let _ = reader.join();
            return Err(format!(
                "plug-in {source_id} exceeded its {timeout:.3}s timeout"
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

type PluginResult = (String, Result<Option<Page>, String>);

/// Poll plug-ins on worker threads. The display loop never waits for a command.
pub struct PluginPoller {
    configuration: Vec<(String, Value)>,
    jobs: HashSet<String>,
    next_run: HashMap<String, f64>,
    pages: HashMap<String, Page>,
    tx: Sender<PluginResult>,
    rx: Receiver<PluginResult>,
}

impl PluginPoller {
    pub fn new(configuration: Vec<(String, Value)>) -> Self {
        let (tx, rx) = mpsc::channel();
        let next_run = configuration
            .iter()
            .map(|(key, _)| (key.clone(), 0.0))
            .collect();
        Self {
            configuration,
            jobs: HashSet::new(),
            next_run,
            pages: HashMap::new(),
            tx,
            rx,
        }
    }

    pub fn poll(&mut self, now: f64) {
        while let Ok((name, result)) = self.rx.try_recv() {
            self.jobs.remove(&name);
            match result {
                Ok(Some(page)) => {
                    self.pages.insert(name, page);
                }
                Ok(None) => {
                    self.pages.remove(&name);
                }
                Err(error) => eprintln!("cloudkey-display: plug-in {name} failed: {error}"),
            }
        }
        for (name, options) in &self.configuration {
            if self.jobs.contains(name) || now < *self.next_run.get(name).unwrap_or(&0.0) {
                continue;
            }
            let command = options.get("command").and_then(Value::as_str).unwrap_or("");
            let timeout = options
                .get("timeout")
                .and_then(number)
                .filter(|n| *n > 0.0)
                .unwrap_or(DEFAULT_PLUGIN_TIMEOUT);
            let interval = options
                .get("interval")
                .and_then(number)
                .filter(|n| *n > 0.0)
                .unwrap_or(10.0);
            self.next_run.insert(name.clone(), now + interval);
            if command.trim().is_empty() {
                eprintln!("cloudkey-display: plug-in {name} has no command");
                continue;
            }
            self.jobs.insert(name.clone());
            let name_owned = name.clone();
            let command_owned = command.to_owned();
            let tx = self.tx.clone();
            thread::spawn(move || {
                let result = run_plugin(&command_owned, timeout, &format!("plugin:{name_owned}"));
                let _ = tx.send((name_owned, result));
            });
        }
    }

    pub fn active_pages(&self, now: f64) -> Vec<Page> {
        self.configuration
            .iter()
            .filter_map(|(name, _)| self.pages.get(name))
            .filter(|page| page.is_fresh(now))
            .cloned()
            .collect()
    }
}

pub fn ipv4_address(ip_json: Option<&str>) -> String {
    let override_value = std::env::var("CLOUDKEY_DISPLAY_ADDRESS").unwrap_or_default();
    ipv4_address_with_override(ip_json, &override_value)
}

fn query_ip_json() -> Option<String> {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new("ip")
        .args(["-j", "-4", "addr", "show", "scope", "global"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut limited = stdout.take((MAX_PLUGIN_OUTPUT + 1) as u64);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().ok()?;
        }
        if let Some(result) = status.as_ref() {
            if reader.is_finished() {
                if !result.success() {
                    return None;
                }
                let bytes = reader.join().ok()?.ok()?;
                if bytes.len() > MAX_PLUGIN_OUTPUT {
                    return None;
                }
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        if Instant::now() >= deadline {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            let _ = reader.join();
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn ipv4_address_with_override(ip_json: Option<&str>, override_value: &str) -> String {
    let trimmed = override_value.trim();
    if !trimmed.is_empty() {
        return trimmed.chars().take(MAX_TEXT_LENGTH).collect();
    }
    let json = ip_json
        .map(str::to_owned)
        .or_else(query_ip_json)
        .unwrap_or_default();
    let mut addresses: Vec<(String, u64)> = Vec::new();
    if let Ok(Value::Array(interfaces)) = serde_json::from_str::<Value>(&json) {
        for interface in interfaces {
            if interface.get("ifname").and_then(Value::as_str) == Some("lo") {
                continue;
            }
            if let Some(infos) = interface.get("addr_info").and_then(Value::as_array) {
                for info in infos {
                    if info.get("family").and_then(Value::as_str) == Some("inet") {
                        if let Some(address) = info.get("local").and_then(Value::as_str) {
                            let prefix =
                                info.get("prefixlen").and_then(Value::as_u64).unwrap_or(32);
                            addresses.push((address.into(), prefix));
                        }
                    }
                }
            }
        }
    }
    if let Some((address, _)) = addresses.iter().find(|(_, prefix)| *prefix < 32) {
        return address.clone();
    }
    if let Some((address, _)) = addresses.first() {
        return address.clone();
    }
    ioctl_ipv4_address()
}

fn ioctl_ipv4_address() -> String {
    let Ok(contents) = fs::read_to_string("/proc/net/dev") else {
        return "no address".into();
    };
    let mut names: Vec<String> = contents
        .lines()
        .skip(2)
        .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim().to_owned()))
        .filter(|name| name != "lo")
        .collect();
    names.sort();
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    if fd < 0 {
        return "no address".into();
    }
    for name in names {
        let mut request = [0u8; 40];
        for (slot, byte) in request
            .iter_mut()
            .take(15)
            .zip(name.as_bytes().iter().copied())
        {
            if byte == 0 {
                break;
            }
            *slot = byte;
        }
        let result = unsafe { libc::ioctl(fd, 0x8915 as libc::Ioctl, request.as_mut_ptr()) };
        if result == 0 {
            let bytes: [u8; 4] = request[20..24].try_into().unwrap_or([0; 4]);
            let address = Ipv4Addr::from(bytes);
            if !address.is_loopback() {
                unsafe {
                    libc::close(fd);
                }
                return address.to_string();
            }
        }
    }
    unsafe {
        libc::close(fd);
    }
    "no address".into()
}

pub fn system_page(
    now: f64,
    hostname: Option<&str>,
    address: Option<&str>,
    uptime: Option<&str>,
    load: Option<&str>,
    temperature: Option<&str>,
) -> Page {
    let hostname = bounded_non_empty_text(hostname, system_hostname);
    let address = bounded_non_empty_text(address, || ipv4_address(None));
    let uptime = uptime.map(str::to_owned).unwrap_or_else(|| {
        fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .map(|seconds| {
                format!(
                    "{}d {:02}:{:02}",
                    (seconds / 86400.0) as u64,
                    (seconds as u64 % 86400) / 3600,
                    (seconds as u64 % 3600) / 60
                )
            })
            .unwrap_or_else(|| "unknown".into())
    });
    let load = load.map(str::to_owned).unwrap_or_else(|| {
        fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next().map(str::to_owned))
            .unwrap_or_else(|| "unknown".into())
    });
    let temperature = temperature.map(str::to_owned).unwrap_or_else(|| {
        fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|value| format!("{:.1}", value / 1000.0))
            .unwrap_or_else(|| "unknown".into())
    });
    let uptime = bounded_non_empty_text(Some(&uptime), || "unknown".into());
    let load = bounded_non_empty_text(Some(&load), || "unknown".into());
    let temperature = bounded_non_empty_text(Some(&temperature), || "unknown".into());
    Page {
        source_id: "system".into(),
        updated_at: now,
        data: PageData {
            title: hostname,
            ttl: 5.0,
            alert: false,
            flows: Vec::new(),
            scene: None,
            items: vec![
                Item {
                    label: "IP".into(),
                    value: Value::String(bounded_non_empty_text(Some(&address), || {
                        "no address".into()
                    })),
                    unit: None,
                    icon: Some("network".into()),
                    bar: None,
                },
                Item {
                    label: "UP".into(),
                    value: Value::String(bounded_non_empty_text(Some(&uptime), || {
                        "unknown".into()
                    })),
                    unit: None,
                    icon: Some("clock".into()),
                    bar: None,
                },
                Item {
                    label: "LOAD".into(),
                    value: Value::String(bounded_non_empty_text(Some(&load), || "unknown".into())),
                    unit: None,
                    icon: None,
                    bar: None,
                },
                Item {
                    label: "CPU".into(),
                    value: Value::String(bounded_non_empty_text(Some(&temperature), || {
                        "unknown".into()
                    })),
                    unit: Some("C".into()),
                    icon: Some("thermometer".into()),
                    bar: None,
                },
            ],
        },
    }
}

fn bounded_non_empty_text(value: Option<&str>, fallback: impl FnOnce() -> String) -> String {
    let bounded = value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| text.chars().take(MAX_TEXT_LENGTH).collect::<String>());
    match bounded.filter(|text| !text.is_empty()) {
        Some(text) => text,
        None => fallback().chars().take(MAX_TEXT_LENGTH).collect(),
    }
}

fn system_hostname() -> String {
    let mut bytes = [0 as libc::c_char; 256];
    if unsafe { libc::gethostname(bytes.as_mut_ptr(), bytes.len()) } != 0 {
        return "System".into();
    }
    let text = unsafe { std::ffi::CStr::from_ptr(bytes.as_ptr()) }
        .to_string_lossy()
        .trim()
        .to_owned();
    if text.is_empty() {
        "System".into()
    } else {
        text
    }
}

pub fn extra_item(line: &str) -> (String, String) {
    let text: String = line.trim().chars().take(MAX_TEXT_LENGTH).collect();
    if let Some((label, value)) = text.split_once(": ") {
        if !label.trim().is_empty() && !value.trim().is_empty() {
            return (label.trim().into(), value.trim().into());
        }
    }
    let mut words = text.splitn(2, char::is_whitespace);
    let first = words.next().unwrap_or("");
    if let Some(rest) = words.next() {
        if !rest.trim().is_empty() {
            return (first.into(), rest.trim().into());
        }
    }
    ("Info".into(), text)
}

pub fn extra_page(path: &Path, now: f64) -> Option<Page> {
    let text = fs::read_to_string(path).ok()?;
    let items: Vec<Value> = text
        .lines()
        .take(3)
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (label, value) = extra_item(line);
            serde_json::json!({"label":label,"value":value})
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let raw = serde_json::json!({"version":1,"title":"Extra","ttl":5,"items":items});
    validate_page(&raw, "extra", now).ok()
}

pub fn collect_pages(
    now: f64,
    page_dir: &Path,
    plugin_pages: &[Page],
    extra_file: &Path,
) -> Vec<Page> {
    let mut pages = vec![system_page(now, None, None, None, None, None)];
    if let Some(extra) = extra_page(extra_file, now) {
        pages.push(extra);
    }
    pages.extend(
        plugin_pages
            .iter()
            .filter(|page| page.is_fresh(now))
            .cloned(),
    );
    if let Ok(entries) = fs::read_dir(page_dir) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        files.sort();
        pages.extend(
            files
                .iter()
                .filter_map(|path| read_page_file(path, Some(now))),
        );
    }
    pages
        .into_iter()
        .filter(|page| page.is_fresh(now))
        .collect()
}

type SceneGlyphCache = Mutex<HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>>;

pub struct Renderer {
    font: Font,
    scene_glyphs: SceneGlyphCache,
}

impl Renderer {
    pub fn bundled() -> Self {
        Self::from_bytes(DEFAULT_FONT).expect("bundled font is valid")
    }

    pub fn from_path(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        Self::from_bytes(&bytes)
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Font::from_bytes(bytes, FontSettings::default())
            .map(|font| Self {
                font,
                scene_glyphs: Mutex::new(HashMap::new()),
            })
            .map_err(|e| format!("cannot load font: {e:?}"))
    }

    pub fn render(&self, page: &Page, time_seconds: f64) -> Vec<u8> {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        self.render_into(&mut pixels, &page.data, time_seconds);
        pixels
    }

    pub fn render_into(&self, pixels: &mut [u8], data: &PageData, time_seconds: f64) {
        assert_eq!(pixels.len(), WIDTH * HEIGHT);
        pixels.fill(0);
        if let Some(scene) = &data.scene {
            scene::render_scene(self, pixels, scene, time_seconds);
        } else if data.flows.iter().any(|flow| flow.level > 0.0) {
            self.draw_flow_page(pixels, data, time_seconds);
        } else {
            self.draw_standard_page(pixels, data);
        }
    }

    pub(crate) fn scene_text_width(&self, size: f32, text: &str) -> f32 {
        text_width(&self.font, size, text)
    }

    pub(crate) fn draw_scene_text(
        &self,
        pixels: &mut [u8],
        size: f32,
        x: i32,
        y: i32,
        text: &str,
        color: u8,
    ) {
        let ascent = self
            .font
            .horizontal_line_metrics(size)
            .map(|metrics| metrics.ascent)
            .unwrap_or(size * 0.8);
        let baseline = y as f32 + ascent;
        let mut cursor = x as f32;
        let mut glyphs = self
            .scene_glyphs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for character in text.chars() {
            let key = (character, size.to_bits());
            if !glyphs.contains_key(&key) && glyphs.len() < MAX_SCENE_GLYPHS {
                glyphs.insert(key, self.font.rasterize(character, size));
            }
            if let Some((metrics, bitmap)) = glyphs.get(&key) {
                draw_glyph_over(pixels, metrics, bitmap, cursor, baseline, color);
                cursor += metrics.advance_width;
            } else {
                let (metrics, bitmap) = self.font.rasterize(character, size);
                draw_glyph_over(pixels, &metrics, &bitmap, cursor, baseline, color);
                cursor += metrics.advance_width;
            }
        }
    }

    fn draw_standard_page(&self, p: &mut [u8], data: &PageData) {
        let count = data.items.len();
        let mut title_width = WIDTH as i32 - 8;
        if count >= 3 {
            for (column, item) in data.items.iter().take(2).enumerate() {
                if item.icon.as_deref().is_some_and(|s| !s.is_empty()) {
                    title_width = column as i32 * (WIDTH as i32 / 2) + 4 + 60 - 4 - 4;
                    break;
                }
            }
        }
        let title = fit_text(
            &self.font,
            10.0,
            &safe_text(&data.title),
            title_width as usize,
        );
        self.text(p, 10.0, 4, 1, &title, 255);
        match count {
            1 => {
                let item = &data.items[0];
                self.text(
                    p,
                    9.0,
                    4,
                    13,
                    &fit_text(&self.font, 9.0, &safe_text(&item.label), 112),
                    200,
                );
                let icon_box = (137, 15, 157, 35);
                draw_icon(p, item.icon.as_deref(), icon_box, item.bar);
                let available = if item.icon.as_deref().is_some_and(|icon| !icon.is_empty()) {
                    128
                } else {
                    WIDTH - 8
                };
                let value = value_text(item);
                let size = (12..=26)
                    .rev()
                    .find(|size| text_width(&self.font, *size as f32, &value) <= available as f32)
                    .unwrap_or(11);
                self.text(
                    p,
                    size as f32,
                    4,
                    25,
                    &fit_text(&self.font, size as f32, &value, available),
                    255,
                );
                draw_bar(p, item.bar, (4, 53, 155, 58));
            }
            2 => {
                let cell = WIDTH / 2;
                let shared = shared_two_item_size(&self.font, &data.items);
                for (index, item) in data.items.iter().enumerate() {
                    let x = index as i32 * cell as i32 + 4;
                    draw_icon(p, item.icon.as_deref(), (x + 55, 17, x + 72, 34), item.bar);
                    self.text(
                        p,
                        9.0,
                        x,
                        14,
                        &fit_text(&self.font, 9.0, &safe_text(&item.label), 65),
                        200,
                    );
                    let value = value_text(item);
                    self.text(
                        p,
                        shared as f32,
                        x,
                        29,
                        &fit_text(&self.font, shared as f32, &value, cell - 10),
                        255,
                    );
                    draw_bar(p, item.bar, (x, 52, x + cell as i32 - 8, 58));
                }
            }
            _ => {
                let cell = WIDTH / 2;
                let cell_height = (HEIGHT - 13) / 2;
                for (index, item) in data.items.iter().enumerate() {
                    let column = index % 2;
                    let row = index / 2;
                    let x = column as i32 * cell as i32 + 4;
                    let y = 12 + row as i32 * cell_height as i32;
                    draw_icon(
                        p,
                        item.icon.as_deref(),
                        (x + 60, y + 1, x + 74, y + 13),
                        item.bar,
                    );
                    self.text(
                        p,
                        8.0,
                        x,
                        y,
                        &fit_text(&self.font, 8.0, &safe_text(&item.label), 55),
                        200,
                    );
                    let value = value_text(item);
                    let largest = if item.bar.is_some() { 10 } else { 12 };
                    let size = (8..=largest)
                        .rev()
                        .find(|size| {
                            text_width(&self.font, *size as f32, &value) <= (cell - 15) as f32
                        })
                        .unwrap_or(8);
                    self.text(
                        p,
                        size as f32,
                        x,
                        y + 8,
                        &fit_text(&self.font, size as f32, &value, cell - 15),
                        255,
                    );
                    draw_bar(
                        p,
                        item.bar,
                        (
                            x,
                            y + cell_height as i32 - 3,
                            x + cell as i32 - 8,
                            y + cell_height as i32 - 1,
                        ),
                    );
                }
            }
        }
    }

    fn draw_flow_page(&self, p: &mut [u8], data: &PageData, time_seconds: f64) {
        for flow in data.flows.iter().filter(|flow| flow.level > 0.0) {
            let (start, end) = flow_lane(flow.from, flow.to);
            draw_line(p, start.0, start.1, end.0, end.1, 40, 1);
            for_each_flow_dot(start, end, flow.level, time_seconds, |x, y| {
                fill_rect(p, x, y, x + 1, y + 1, 255);
            });
        }
        for (index, item) in data.items.iter().enumerate() {
            let (icon_box, text_box, text_y, right_aligned) = match index {
                0 => (flow_icon_box(0), flow_text_box(0), 0, false),
                1 => (flow_icon_box(1), flow_text_box(1), 0, true),
                2 => (flow_icon_box(2), flow_text_box(2), 40, false),
                _ => (flow_icon_box(3), flow_text_box(3), 40, true),
            };
            draw_icon(p, item.icon.as_deref(), icon_box, item.bar);
            let (x0, _, x1, _) = text_box;
            let max_width = (x1 - x0) as usize;
            let (size, value) = fit_flow_value(&self.font, &value_text(item), max_width);
            let (ink_left, ink_right) = text_ink_bounds(&self.font, size as f32, &value);
            let text_x = if right_aligned {
                x1 - ink_right
            } else {
                x0 - ink_left
            };
            self.text(p, size as f32, text_x, text_y, &value, 255);
        }
    }

    fn text(&self, pixels: &mut [u8], size: f32, x: i32, y: i32, text: &str, color: u8) {
        draw_text(pixels, &self.font, size, x, y, text, color);
    }
}

fn value_text(item: &Item) -> String {
    let raw = match &item.value {
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            if number.is_f64() {
                number
                    .as_f64()
                    .map(format_general_float)
                    .unwrap_or_else(|| number.to_string())
            } else {
                number.to_string()
            }
        }
        _ => String::new(),
    };
    let raw = item
        .unit
        .as_ref()
        .filter(|unit| !unit.is_empty())
        .map(|unit| format!("{raw} {unit}"))
        .unwrap_or(raw);
    safe_text(&raw)
}

fn shared_two_item_size(font: &Font, items: &[Item]) -> u8 {
    let mut shared = 16u8;
    for item in items {
        for size in (9..=shared).rev() {
            shared = size;
            if text_width(font, size as f32, &value_text(item)) <= (WIDTH / 2 - 10) as f32 {
                break;
            }
        }
    }
    shared
}

fn safe_text(text: &str) -> String {
    text.chars()
        .map(|ch| if (' '..='~').contains(&ch) { ch } else { '?' })
        .collect()
}

fn text_width(font: &Font, size: f32, text: &str) -> f32 {
    text.chars()
        .map(|ch| font.metrics(ch, size).advance_width)
        .sum()
}

fn text_ink_bounds(font: &Font, size: f32, text: &str) -> (i32, i32) {
    let mut cursor = 0.0f32;
    let mut bounds: Option<(i32, i32)> = None;
    for ch in text.chars() {
        let metrics = font.metrics(ch, size);
        let left = cursor.round() as i32 + metrics.xmin;
        let right = left + metrics.width as i32;
        if metrics.width > 0 && metrics.height > 0 {
            bounds = Some(match bounds {
                Some((min_x, max_x)) => (min_x.min(left), max_x.max(right)),
                None => (left, right),
            });
        }
        cursor += metrics.advance_width;
    }
    bounds.unwrap_or((0, 0))
}

fn text_ink_width(font: &Font, size: f32, text: &str) -> usize {
    let (left, right) = text_ink_bounds(font, size, text);
    (right - left).max(0) as usize
}

fn fit_text(font: &Font, size: f32, text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text_width(font, size, text) <= max_width as f32 {
        return text.into();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        let mut candidate: String = chars.iter().collect();
        candidate.push_str("...");
        if text_width(font, size, &candidate) <= max_width as f32 {
            return candidate;
        }
        chars.pop();
    }
    String::new()
}

fn fit_flow_value(font: &Font, text: &str, max_width: usize) -> (u8, String) {
    for size in (10..=14).rev() {
        if text_ink_width(font, size as f32, text) <= max_width {
            return (size, text.to_owned());
        }
    }
    let size = 10;
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        let mut candidate: String = chars.iter().collect();
        candidate.push_str("...");
        if text_ink_width(font, size as f32, &candidate) <= max_width {
            return (size, candidate);
        }
        chars.pop();
    }
    (size, String::new())
}

fn for_each_flow_dot(
    start: (i32, i32),
    end: (i32, i32),
    level: f64,
    time_seconds: f64,
    mut draw: impl FnMut(i32, i32),
) {
    if level <= 0.0 {
        return;
    }
    let dx = (end.0 - start.0) as f64;
    let dy = (end.1 - start.1) as f64;
    let length = (dx * dx + dy * dy).sqrt();
    if length < 1.0 {
        return;
    }
    let speed = 8.0 + (level - 1.0).max(0.0) * (32.0 / 99.0);
    let phase = (time_seconds.max(0.0) * speed).rem_euclid(8.0);
    let mut distance = phase;
    while distance <= length {
        let t = distance / length;
        let x = (start.0 as f64 + dx * t).round() as i32;
        let y = (start.1 as f64 + dy * t).round() as i32;
        draw(x, y);
        distance += 8.0;
    }
}

fn draw_text(p: &mut [u8], font: &Font, size: f32, x: i32, y: i32, text: &str, color: u8) {
    let ascent = font
        .horizontal_line_metrics(size)
        .map(|m| m.ascent)
        .unwrap_or(size * 0.8);
    let baseline = y as f32 + ascent;
    let mut cursor = x as f32;
    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, size);
        draw_glyph(p, &metrics, &bitmap, cursor, baseline, color);
        cursor += metrics.advance_width;
    }
}

fn draw_glyph(
    pixels: &mut [u8],
    metrics: &fontdue::Metrics,
    bitmap: &[u8],
    cursor: f32,
    baseline: f32,
    color: u8,
) {
    let left = cursor.round() as i32 + metrics.xmin;
    let top = (baseline - metrics.ymin as f32 - metrics.height as f32).round() as i32;
    for row in 0..metrics.height {
        for column in 0..metrics.width {
            let px = left + column as i32;
            let py = top + row as i32;
            if px >= 0 && py >= 0 && px < WIDTH as i32 && py < HEIGHT as i32 {
                let coverage = bitmap[row * metrics.width + column] as u16;
                let index = py as usize * WIDTH + px as usize;
                let added = (u16::from(color) * coverage + 127) / 255;
                pixels[index] = (u16::from(pixels[index]).max(added)) as u8;
            }
        }
    }
}

fn draw_glyph_over(
    pixels: &mut [u8],
    metrics: &fontdue::Metrics,
    bitmap: &[u8],
    cursor: f32,
    baseline: f32,
    color: u8,
) {
    let left = cursor.round() as i32 + metrics.xmin;
    let top = (baseline - metrics.ymin as f32 - metrics.height as f32).round() as i32;
    for row in 0..metrics.height {
        for column in 0..metrics.width {
            let px = left + column as i32;
            let py = top + row as i32;
            if px >= 0 && py >= 0 && px < WIDTH as i32 && py < HEIGHT as i32 {
                let coverage = u32::from(bitmap[row * metrics.width + column]);
                let index = py as usize * WIDTH + px as usize;
                let foreground = u32::from(color) * coverage;
                let background = u32::from(pixels[index]) * (255 - coverage);
                pixels[index] = ((foreground + background + 127) / 255) as u8;
            }
        }
    }
}

fn put_pixel(p: &mut [u8], x: i32, y: i32, grey: u8) {
    if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
        let index = y as usize * WIDTH + x as usize;
        p[index] = p[index].max(grey);
    }
}

fn set_pixel(p: &mut [u8], x: i32, y: i32, grey: u8) {
    if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
        p[y as usize * WIDTH + x as usize] = grey;
    }
}

fn draw_line(p: &mut [u8], mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u8, width: i32) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        fill_rect(
            p,
            x0 - width / 2,
            y0 - width / 2,
            x0 + width / 2,
            y0 + width / 2,
            color,
        );
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

fn fill_rect(p: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, color: u8) {
    for y in y0.min(y1)..=y0.max(y1) {
        for x in x0.min(x1)..=x0.max(x1) {
            put_pixel(p, x, y, color);
        }
    }
}

fn outline_rect(p: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, color: u8) {
    draw_line(p, x0, y0, x1, y0, color, 1);
    draw_line(p, x1, y0, x1, y1, color, 1);
    draw_line(p, x1, y1, x0, y1, color, 1);
    draw_line(p, x0, y1, x0, y0, color, 1);
}

fn draw_ellipse(p: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, color: u8, fill: bool) {
    let rx = ((x1 - x0).abs() as f64 / 2.0).max(1.0);
    let ry = ((y1 - y0).abs() as f64 / 2.0).max(1.0);
    let cx = (x0 + x1) as f64 / 2.0;
    let cy = (y0 + y1) as f64 / 2.0;
    for y in y0.min(y1)..=y0.max(y1) {
        for x in x0.min(x1)..=x0.max(x1) {
            let dx = (x as f64 - cx) / rx;
            let dy = (y as f64 - cy) / ry;
            let radius = dx * dx + dy * dy;
            if (fill && radius <= 1.0) || (!fill && (0.75..=1.3).contains(&radius)) {
                put_pixel(p, x, y, color);
            }
        }
    }
}

fn rounded_outline(p: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, radius: i32, color: u8) {
    let r = radius.max(1);
    draw_line(p, x0 + r, y0, x1 - r, y0, color, 1);
    draw_line(p, x1, y0 + r, x1, y1 - r, color, 1);
    draw_line(p, x1 - r, y1, x0 + r, y1, color, 1);
    draw_line(p, x0, y1 - r, x0, y0 + r, color, 1);
    for (cx, cy, start, end) in [
        (x0 + r, y0 + r, 180.0, 270.0),
        (x1 - r, y0 + r, 270.0, 360.0),
        (x1 - r, y1 - r, 0.0, 90.0),
        (x0 + r, y1 - r, 90.0, 180.0),
    ] {
        let steps = 8;
        for i in 0..=steps {
            let angle = (start + (end - start) * i as f64 / steps as f64).to_radians();
            put_pixel(
                p,
                cx + (r as f64 * angle.cos()).round() as i32,
                cy + (r as f64 * angle.sin()).round() as i32,
                color,
            );
        }
    }
}

fn draw_icon(p: &mut [u8], name: Option<&str>, b: (i32, i32, i32, i32), bar: Option<f64>) {
    let Some(name) = name.filter(|name| {
        matches!(
            *name,
            "sun" | "house" | "battery" | "grid" | "pylon" | "thermometer" | "network" | "clock"
        )
    }) else {
        return;
    };
    let (x0, y0, x1, y1) = b;
    let width = (x1 - x0).max(1);
    let height = (y1 - y0).max(1);
    let cx = (x0 + x1) / 2;
    let cy = (y0 + y1) / 2;
    let radius = 2.max(width.min(height) / 4);
    match name {
        "sun" => {
            draw_ellipse(
                p,
                cx - radius,
                cy - radius,
                cx + radius,
                cy + radius,
                255,
                false,
            );
            for (dx, dy) in [
                (0, -1),
                (1, -1),
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
            ] {
                let start = (cx + dx * (radius + 2), cy + dy * (radius + 2));
                let end = (
                    cx + dx * (radius + 4).max(width / 2),
                    cy + dy * (radius + 4).max(height / 2),
                );
                draw_line(p, start.0, start.1, end.0, end.1, 255, 1);
            }
        }
        "house" => {
            let left = x0 + 1;
            let right = x1 - 1;
            let top = y0 + height / 2;
            let bottom = y1 - 1;
            draw_line(p, left, top, cx, y0 + 1, 255, 1);
            draw_line(p, cx, y0 + 1, right, top, 255, 1);
            draw_line(p, right, top, right, bottom, 255, 1);
            draw_line(p, right, bottom, left, bottom, 255, 1);
            draw_line(p, left, bottom, left, top, 255, 1);
            outline_rect(p, cx - 2, bottom - 5, cx + 2, bottom, 255);
        }
        "battery" => {
            let left = x0 + 1;
            let top = y0 + 2;
            let right = x1 - 3;
            let bottom = y1 - 2;
            outline_rect(p, left, top, right, bottom, 255);
            fill_rect(p, right + 1, cy - 2, x1 - 1, cy + 2, 255);
            let level = bar.unwrap_or(50.0).clamp(0.0, 100.0);
            let fill_width = (level / 100.0 * (right - left - 2).max(0) as f64) as i32;
            if fill_width > 0 {
                fill_rect(p, left + 2, top + 2, left + 1 + fill_width, bottom - 2, 255);
            }
        }
        "grid" | "pylon" => {
            let top = y0 + 1;
            let bottom = y1 - 1;
            draw_line(p, cx, top, cx, bottom, 255, 1);
            for offset in [height / 3, height / 2] {
                let y = y0 + offset;
                draw_line(p, x0 + 2, y, x1 - 2, y, 255, 1);
                draw_line(p, x0 + 2, y, cx, top, 255, 1);
                draw_line(p, x1 - 2, y, cx, top, 255, 1);
            }
            draw_line(p, x0 + 3, bottom, x1 - 3, bottom, 255, 1);
        }
        "thermometer" => {
            let stem = cx;
            rounded_outline(p, stem - 2, y0 + 1, stem + 2, y1 - 4, 2, 255);
            draw_line(p, stem, y0 + 4, stem, y1 - 5, 255, 1);
            draw_ellipse(p, stem - 4, y1 - 8, stem + 4, y1, 255, false);
            draw_ellipse(p, stem - 2, y1 - 6, stem + 2, y1 - 2, 255, true);
        }
        "network" => {
            let nodes = [(x0 + 3, cy), (x1 - 3, y0 + 3), (x1 - 3, y1 - 3)];
            draw_line(p, nodes[0].0, nodes[0].1, nodes[1].0, nodes[1].1, 255, 1);
            draw_line(p, nodes[0].0, nodes[0].1, nodes[2].0, nodes[2].1, 255, 1);
            for (x, y) in nodes {
                draw_ellipse(p, x - 2, y - 2, x + 2, y + 2, 255, true);
            }
        }
        "clock" => {
            draw_ellipse(p, x0 + 1, y0 + 1, x1 - 1, y1 - 1, 255, false);
            draw_line(p, cx, cy, cx, y0 + 3, 255, 1);
            draw_line(p, cx, cy, x1 - 4, cy + 2, 255, 1);
        }
        _ => {}
    }
}

fn draw_bar(p: &mut [u8], bar: Option<f64>, b: (i32, i32, i32, i32)) {
    let Some(bar) = bar else {
        return;
    };
    let (x0, y0, x1, y1) = b;
    outline_rect(p, x0, y0, x1, y1, 180);
    let fill_right = x0 + 1 + ((x1 - x0 - 1) as f64 * bar / 100.0) as i32;
    if fill_right > x0 + 1 {
        fill_rect(p, x0 + 1, y0 + 1, (x1 - 1).min(fill_right), y1 - 1, 255);
    }
}

pub fn flow_lane(from: usize, to: usize) -> ((i32, i32), (i32, i32)) {
    match (from, to) {
        (0, 1) => ((64, 11), (96, 11)),
        (1, 0) => ((96, 11), (64, 11)),
        (2, 3) => ((64, 48), (96, 48)),
        (3, 2) => ((96, 48), (64, 48)),
        (0, 2) => ((54, 21), (54, 38)),
        (2, 0) => ((54, 38), (54, 21)),
        (1, 3) => ((106, 21), (106, 38)),
        (3, 1) => ((106, 38), (106, 21)),
        (0, 3) => ((64, 20), (96, 38)),
        (3, 0) => ((96, 38), (64, 20)),
        (2, 1) => ((64, 38), (96, 20)),
        (1, 2) => ((96, 20), (64, 38)),
        _ => ((0, 0), (0, 0)),
    }
}

pub fn flow_text_box(index: usize) -> (i32, i32, i32, i32) {
    match index {
        0 => (2, 2, 44, 19),
        1 => (116, 2, 158, 19),
        2 => (2, 40, 44, 58),
        _ => (116, 40, 158, 58),
    }
}

pub fn flow_icon_box(index: usize) -> (i32, i32, i32, i32) {
    match index {
        0 => (46, 3, 62, 19),
        1 => (98, 3, 114, 19),
        2 => (46, 40, 62, 56),
        _ => (98, 40, 114, 56),
    }
}

pub fn night_factor(
    hour: u32,
    minute: u32,
    start: &str,
    end: &str,
    day: f64,
    night: f64,
    blank: bool,
) -> Result<f64, String> {
    let parse = |value: &str| -> Result<u32, String> {
        let (h, m) = value
            .split_once(':')
            .ok_or_else(|| format!("invalid local time {value:?}; expected HH:MM"))?;
        if h.len() != 2 || m.len() != 2 {
            return Err(format!("invalid local time {value:?}; expected HH:MM"));
        }
        let h = h
            .parse::<u32>()
            .map_err(|_| format!("invalid local time {value:?}; expected HH:MM"))?;
        let m = m
            .parse::<u32>()
            .map_err(|_| format!("invalid local time {value:?}; expected HH:MM"))?;
        if h > 23 || m > 59 {
            return Err(format!("invalid local time {value:?}; expected HH:MM"));
        }
        Ok(h * 60 + m)
    };
    let start = parse(start)?;
    let end = parse(end)?;
    let current = hour * 60 + minute;
    let is_night = if start == end {
        false
    } else if start < end {
        start <= current && current < end
    } else {
        current >= start || current < end
    };
    Ok(if is_night {
        if blank {
            0.0
        } else {
            night.clamp(0.0, 1.0)
        }
    } else {
        day.clamp(0.0, 1.0)
    })
}

pub fn local_night_factor(
    now: f64,
    start: &str,
    end: &str,
    day: f64,
    night: f64,
    blank: bool,
) -> Result<f64, String> {
    let timestamp = now as _;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    if unsafe { libc::localtime_r(&timestamp, local.as_mut_ptr()) }.is_null() {
        return Err("cannot read local time".into());
    }
    let local = unsafe { local.assume_init() };
    night_factor(
        local.tm_hour as u32,
        local.tm_min as u32,
        start,
        end,
        day,
        night,
        blank,
    )
}

const BURN_IN_PATH: &[(i32, i32)] = &[
    (0, 0),
    (1, 0),
    (2, 0),
    (2, 1),
    (2, 2),
    (1, 2),
    (0, 2),
    (-1, 2),
    (-2, 2),
    (-2, 1),
    (-2, 0),
    (-2, -1),
    (-2, -2),
    (-1, -2),
    (0, -2),
    (1, -2),
    (2, -2),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
];

pub fn apply_brightness(pixels: &mut [u8], factor: f64) {
    let factor = factor.clamp(0.0, 1.0);
    for value in pixels {
        *value = (*value as f64 * factor + 0.5) as u8;
    }
}

pub fn move_for_burn_in(pixels: &mut [u8], now: f64, step_seconds: u64) {
    let mut scratch = vec![0; pixels.len()];
    move_for_burn_in_with_scratch(pixels, &mut scratch, now, step_seconds);
}

pub fn move_for_burn_in_with_scratch(
    pixels: &mut [u8],
    scratch: &mut [u8],
    now: f64,
    step_seconds: u64,
) {
    assert_eq!(pixels.len(), scratch.len());
    let step = step_seconds.max(1);
    let index = ((now.max(0.0) as u64 / step) as usize) % BURN_IN_PATH.len();
    let (dx, dy) = BURN_IN_PATH[index];
    scratch.copy_from_slice(pixels);
    pixels.fill(0);
    for y in 0..HEIGHT as i32 {
        for x in 0..WIDTH as i32 {
            let sx = x - dx;
            let sy = y - dy;
            if (0..WIDTH as i32).contains(&sx) && (0..HEIGHT as i32).contains(&sy) {
                pixels[y as usize * WIDTH + x as usize] =
                    scratch[sy as usize * WIDTH + sx as usize];
            }
        }
    }
}

pub fn read_framebuffer_mode(sysfs: &Path) -> Result<FramebufferMode, String> {
    let read = |name: &str| -> Result<String, String> {
        fs::read_to_string(sysfs.join(name))
            .map(|s| s.trim().to_owned())
            .map_err(|e| e.to_string())
    };
    let bits = read("bits_per_pixel")?
        .parse::<u32>()
        .map_err(|e| e.to_string())?;
    let dimensions = read("virtual_size")?;
    let (width, height) = dimensions
        .split_once(',')
        .ok_or("invalid framebuffer dimensions")?;
    let width = width.parse::<usize>().map_err(|e| e.to_string())?;
    let height = height.parse::<usize>().map_err(|e| e.to_string())?;
    if !matches!(bits, 16 | 32) {
        return Err(format!("unsupported framebuffer depth: {bits} bpp"));
    }
    let minimum = width
        .checked_mul((bits / 8) as usize)
        .ok_or("invalid framebuffer stride")?;
    let stride = match fs::read_to_string(sysfs.join("stride")) {
        Ok(text) => text.trim().parse::<usize>().map_err(|e| e.to_string())?,
        Err(_) => minimum,
    };
    if width < 1 || height < 1 || stride < minimum {
        return Err("invalid framebuffer dimensions or stride".into());
    }
    Ok(FramebufferMode {
        width,
        height,
        bits_per_pixel: bits,
        stride,
    })
}

pub fn pack_rgb565(
    pixels: &[(u8, u8, u8)],
    width: usize,
    height: usize,
    stride: Option<usize>,
) -> Result<Vec<u8>, String> {
    let row_bytes = width.checked_mul(2).ok_or("RGB565 row is too large")?;
    let stride = stride.unwrap_or(row_bytes);
    if stride < row_bytes || pixels.len() != width * height {
        return Err("RGB565 stride or dimensions are invalid".into());
    }
    let mut packed = vec![0; stride * height];
    for (index, &(red, green, blue)) in pixels.iter().enumerate() {
        let value = ((u16::from(red) * 31 / 255) << 11)
            | ((u16::from(green) * 63 / 255) << 5)
            | (u16::from(blue) * 31 / 255);
        let y = index / width;
        let x = index % width;
        packed[y * stride + x * 2..y * stride + x * 2 + 2].copy_from_slice(&value.to_le_bytes());
    }
    Ok(packed)
}

pub fn pack_xrgb8888(
    pixels: &[(u8, u8, u8)],
    width: usize,
    height: usize,
    stride: Option<usize>,
) -> Result<Vec<u8>, String> {
    let row_bytes = width.checked_mul(4).ok_or("XRGB8888 row is too large")?;
    let stride = stride.unwrap_or(row_bytes);
    if stride < row_bytes || pixels.len() != width * height {
        return Err("XRGB8888 stride or dimensions are invalid".into());
    }
    let mut packed = vec![0; stride * height];
    for (index, &(red, green, blue)) in pixels.iter().enumerate() {
        let y = index / width;
        let x = index % width;
        let offset = y * stride + x * 4;
        packed[offset..offset + 4].copy_from_slice(&[blue, green, red, 0]);
    }
    Ok(packed)
}

pub fn pack_frame(grey: &[u8], mode: FramebufferMode) -> Result<Vec<u8>, String> {
    if grey.len() != WIDTH * HEIGHT {
        return Err("frame must be 160 by 60 pixels".into());
    }
    let scale = |x: usize, y: usize| -> u8 {
        let sx = (x * WIDTH / mode.width.max(1)).min(WIDTH - 1);
        let sy = (y * HEIGHT / mode.height.max(1)).min(HEIGHT - 1);
        grey[sy * WIDTH + sx]
    };
    let mut packed = vec![0; mode.stride * mode.height];
    for y in 0..mode.height {
        for x in 0..mode.width {
            let g = scale(x, y);
            let offset = y * mode.stride;
            if mode.bits_per_pixel == 16 {
                let value = ((u16::from(g) * 31 / 255) << 11)
                    | ((u16::from(g) * 63 / 255) << 5)
                    | (u16::from(g) * 31 / 255);
                let at = offset + x * 2;
                packed[at..at + 2].copy_from_slice(&value.to_le_bytes());
            } else if mode.bits_per_pixel == 32 {
                let at = offset + x * 4;
                packed[at..at + 4].copy_from_slice(&[g, g, g, 0]);
            } else {
                return Err(format!(
                    "unsupported framebuffer depth: {} bpp",
                    mode.bits_per_pixel
                ));
            }
        }
    }
    Ok(packed)
}

pub fn write_framebuffer(grey: &[u8], device: &Path, sysfs: &Path) -> Result<(), String> {
    let mode = read_framebuffer_mode(sysfs)?;
    let data = pack_frame(grey, mode)?;
    let file = File::options()
        .write(true)
        .open(device)
        .map_err(|e| e.to_string())?;
    let mut written = 0;
    while written < data.len() {
        let n = file
            .write_at(&data[written..], written as u64)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("short framebuffer write".into());
        }
        written += n;
    }
    Ok(())
}

const KDSETMODE: libc::c_ulong = 0x4B3A;
const KD_TEXT: libc::c_int = 0x00;
const KD_GRAPHICS: libc::c_int = 0x01;

fn restore_console_with(
    fd: std::os::fd::RawFd,
    mut ioctl: impl FnMut(std::os::fd::RawFd, libc::Ioctl, libc::c_int) -> libc::c_int,
) -> libc::c_int {
    ioctl(fd, KDSETMODE as libc::Ioctl, KD_TEXT)
}

fn restore_console(fd: std::os::fd::RawFd) {
    let _ = restore_console_with(fd, |fd, request, mode| unsafe {
        libc::ioctl(fd, request, mode)
    });
}

pub struct ConsoleGuard(File);

impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        restore_console(self.0.as_raw_fd());
    }
}

pub fn claim_console(tty: &Path) -> Option<ConsoleGuard> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(tty)
        .ok();
    if let Some(file) = &file {
        if unsafe { libc::ioctl(file.as_raw_fd(), KDSETMODE as libc::Ioctl, KD_GRAPHICS) } < 0 {
            eprintln!(
                "cloudkey-display: cannot set {} to graphics mode",
                tty.display()
            );
        }
    } else {
        eprintln!("cloudkey-display: cannot open {}", tty.display());
    }
    file.map(ConsoleGuard)
}

#[derive(Default)]
pub struct PageRotation {
    current: Option<String>,
    alert: Option<String>,
    next_change: f64,
    last_order: Vec<String>,
}

impl PageRotation {
    pub fn select<'a>(
        &mut self,
        pages: &'a [Page],
        now: f64,
        rotate_seconds: f64,
    ) -> Result<&'a Page, String> {
        if pages.is_empty() {
            return Err("at least one page is required".into());
        }
        let order: Vec<String> = pages.iter().map(|page| page.source_id.clone()).collect();
        let alerts: Vec<&Page> = pages.iter().filter(|page| page.data.alert).collect();
        if !alerts.is_empty() {
            let selected = self
                .alert
                .as_ref()
                .and_then(|id| alerts.iter().find(|page| &page.source_id == id).copied())
                .unwrap_or(alerts[0]);
            self.alert = Some(selected.source_id.clone());
            self.current = Some(selected.source_id.clone());
            self.last_order = order;
            return Ok(selected);
        }
        if self.alert.take().is_some() {
            self.current = None;
            self.next_change = 0.0;
        }
        if let Some(current) = self
            .current
            .as_ref()
            .filter(|id| order.contains(id) && now < self.next_change)
        {
            self.last_order = order;
            return pages
                .iter()
                .find(|page| &page.source_id == current)
                .ok_or_else(|| "current page disappeared".to_owned());
        }
        let start = if let Some(current) = &self.current {
            if let Some(position) = order.iter().position(|id| id == current) {
                (position + 1) % order.len()
            } else if let Some(old_position) = self.last_order.iter().position(|id| id == current) {
                let next_previous = &self.last_order[(old_position + 1) % self.last_order.len()];
                order.iter().position(|id| id == next_previous).unwrap_or(0)
            } else {
                0
            }
        } else {
            0
        };
        let selected = &pages[start];
        self.current = Some(selected.source_id.clone());
        self.next_change = now + rotate_seconds;
        self.last_order = order;
        Ok(selected)
    }
}

pub fn write_png(path: &Path, pixels: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(file, WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())
}

pub fn safe_name(value: &str) -> String {
    let name: String = value
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if name.is_empty() {
        "page".into()
    } else {
        name
    }
}

pub fn load_environment() -> Result<DisplayEnvironment, String> {
    let parse = |key: &str, default: &str| -> Result<Value, String> {
        serde_json::from_str(&std::env::var(key).unwrap_or_else(|_| default.into()))
            .map_err(|e| format!("invalid {key}: {e}"))
    };
    let plugins_value = parse("CLOUDKEY_DISPLAY_PAGES", "{}")?;
    let plugins = plugins_value
        .as_object()
        .ok_or("CLOUDKEY_DISPLAY_PAGES must be a JSON object")?
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let night = parse("CLOUDKEY_DISPLAY_NIGHT", "{}")?;
    if !night.is_object() {
        return Err("CLOUDKEY_DISPLAY_NIGHT must be a JSON object".into());
    }
    let rotate = std::env::var("CLOUDKEY_DISPLAY_ROTATE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n: &f64| n.is_finite() && *n > 0.0)
        .unwrap_or(8.0);
    let day = std::env::var("CLOUDKEY_DISPLAY_DAY_LEVEL")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n: &f64| n.is_finite())
        .map(|n| n.clamp(0.0, 1.0))
        .unwrap_or(1.0);
    let fps = std::env::var("CLOUDKEY_DISPLAY_FPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n: &f64| n.is_finite() && (1.0..=MAX_DISPLAY_FPS).contains(n))
        .unwrap_or(25.0);
    let font = std::env::var("CLOUDKEY_DISPLAY_FONT")
        .ok()
        .filter(|s| !s.is_empty());
    Ok((plugins, night, rotate, day, fps, font))
}

pub fn render_environment_frame(
    renderer: &Renderer,
    page: &Page,
    now: f64,
    night: &Value,
    day_level: f64,
    animation_seconds: f64,
) -> Result<Vec<u8>, String> {
    let start = night
        .get("start")
        .and_then(Value::as_str)
        .unwrap_or("22:00");
    let end = night.get("end").and_then(Value::as_str).unwrap_or("07:00");
    let level = night
        .get("level")
        .and_then(number)
        .unwrap_or(0.25)
        .clamp(0.0, 1.0);
    let blank = night.get("blank").and_then(Value::as_bool).unwrap_or(false);
    let factor = local_night_factor(now, start, end, day_level, level, blank)?;
    let mut frame = renderer.render(page, animation_seconds);
    apply_brightness(&mut frame, factor);
    move_for_burn_in(&mut frame, now, 30);
    Ok(frame)
}

/// Read at most three legacy lines and parse a source page for display.
pub fn page_from_json_str(text: &str, source: &str, now: f64) -> Result<Page, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    validate_page(&value, source, now)
}

#[cfg(test)]
mod tests;
