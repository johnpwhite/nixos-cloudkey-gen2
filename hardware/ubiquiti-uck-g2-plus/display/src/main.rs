use cloudkey_display::{
    claim_console, collect_pages, load_environment, move_for_burn_in_with_scratch,
    render_environment_frame, safe_name, write_framebuffer, write_png, Page, PageRotation,
    PluginPoller, Renderer, DEFAULT_PAGE_DIR, EXTRA_FILE, HEIGHT, WIDTH,
};
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn request_stop(_: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

fn install_stop_handlers() -> Result<(), String> {
    STOP_REQUESTED.store(false, Ordering::Relaxed);
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = request_stop as *const () as libc::sighandler_t;
    action.sa_flags = 0;
    if unsafe { libc::sigemptyset(&mut action.sa_mask) } != 0 {
        return Err(format!(
            "cannot prepare signal handler: {}",
            std::io::Error::last_os_error()
        ));
    }
    for signal in [libc::SIGTERM, libc::SIGINT] {
        if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
            return Err(format!(
                "cannot install signal handler: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopAction {
    Continue,
    Stop,
}

fn run_display_loop<E>(
    stop_requested: &AtomicBool,
    mut step: impl FnMut() -> Result<LoopAction, E>,
) -> Result<(), E> {
    while !stop_requested.load(Ordering::Relaxed) {
        if step()? == LoopAction::Stop {
            break;
        }
    }
    Ok(())
}

fn sleep_until_or_stopped(deadline: Instant, stop_requested: &AtomicBool) -> bool {
    loop {
        if stop_requested.load(Ordering::Relaxed) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

#[derive(Default)]
struct Args {
    png: Option<PathBuf>,
    png_dir: Option<PathBuf>,
    frames: Option<(PathBuf, usize)>,
    once: bool,
    page_dir: Option<PathBuf>,
    font: Option<PathBuf>,
}

fn usage() {
    println!("cloudkey-display [--png FILE | --png-dir DIR | --frames DIR N] [--once] [--page-dir DIR] [--font FILE]");
}

fn arguments() -> Result<Args, String> {
    let mut args = Args::default();
    let mut input = env::args().skip(1);
    while let Some(arg) = input.next() {
        match arg.as_str() {
            "--png" => args.png = Some(PathBuf::from(input.next().ok_or("--png requires a file")?)),
            "--png-dir" => {
                args.png_dir = Some(PathBuf::from(
                    input.next().ok_or("--png-dir requires a directory")?,
                ))
            }
            "--frames" => {
                let dir = PathBuf::from(input.next().ok_or("--frames requires a directory")?);
                let count = input
                    .next()
                    .ok_or("--frames requires a frame count")?
                    .parse::<usize>()
                    .map_err(|_| "--frames count must be an integer")?;
                args.frames = Some((dir, count));
            }
            "--once" => args.once = true,
            "--page-dir" => {
                args.page_dir = Some(PathBuf::from(
                    input.next().ok_or("--page-dir requires a directory")?,
                ))
            }
            "--font" => {
                args.font = Some(PathBuf::from(input.next().ok_or("--font requires a file")?))
            }
            "--help" | "-h" => {
                usage();
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let output_modes = usize::from(args.png.is_some())
        + usize::from(args.png_dir.is_some())
        + usize::from(args.frames.is_some());
    if output_modes > 1 {
        return Err("--png, --png-dir, and --frames cannot be used together".into());
    }
    Ok(args)
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn page_animation_time(origins: &mut HashMap<String, f64>, page: &Page, now: f64) -> f64 {
    if page.is_scene() {
        let started = *origins.entry(page.source_id.clone()).or_insert(now);
        (now - started).max(0.0)
    } else {
        now
    }
}

fn run_plugins_once(configuration: &[(String, Value)]) -> Vec<Page> {
    let mut pages = Vec::new();
    for (name, options) in configuration {
        if !options.is_object() {
            eprintln!("cloudkey-display: plug-in {name} configuration is invalid");
            continue;
        }
        let command = options.get("command").and_then(Value::as_str).unwrap_or("");
        if command.trim().is_empty() {
            eprintln!("cloudkey-display: plug-in {name} has no command");
            continue;
        }
        let timeout = options
            .get("timeout")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(5.0);
        match cloudkey_display::run_plugin(command, timeout, &format!("plugin:{name}")) {
            Ok(Some(page)) => pages.push(page),
            Ok(None) => {}
            Err(error) => eprintln!("cloudkey-display: plug-in {name} failed: {error}"),
        }
    }
    pages
}

fn pages_for_output(plugins: &[(String, Value)], page_dir: &Path, one_shot: bool) -> Vec<Page> {
    let plugin_pages = if one_shot {
        run_plugins_once(plugins)
    } else {
        Vec::new()
    };
    collect_pages(
        now_seconds(),
        page_dir,
        &plugin_pages,
        Path::new(EXTRA_FILE),
    )
}

fn selected_preview_page(pages: &[Page]) -> Result<&Page, String> {
    let mut rotation = PageRotation::default();
    let selected = rotation.select(pages, now_seconds(), 8.0)?;
    if selected.data.alert {
        return Ok(selected);
    }
    Ok(pages
        .iter()
        .find(|page| page.has_animation())
        .unwrap_or(selected))
}

fn make_renderer(font: Option<&Path>, env_font: Option<String>) -> Result<Renderer, String> {
    if let Some(path) = font.or(env_font.as_deref().map(Path::new)) {
        Renderer::from_path(path)
    } else {
        Ok(Renderer::bundled())
    }
}

fn execute(args: Args) -> Result<(), String> {
    let (plugins, night, rotate_seconds, day_level, fps, env_font) = load_environment()?;
    let page_dir = args.page_dir.unwrap_or_else(|| {
        env::var("CLOUDKEY_DISPLAY_PAGE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(DEFAULT_PAGE_DIR))
    });
    let renderer = make_renderer(args.font.as_deref(), env_font)?;
    let preview_mode = args.png.is_some() || args.png_dir.is_some() || args.frames.is_some();
    let pages = pages_for_output(&plugins, &page_dir, preview_mode || args.once);
    let now = now_seconds();

    if let Some(path) = args.png {
        let page = selected_preview_page(&pages)?;
        let frame = render_environment_frame(&renderer, page, now, &night, day_level, 0.0)?;
        return write_png(&path, &frame);
    }
    if let Some(directory) = args.png_dir {
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        for (index, page) in pages.iter().enumerate() {
            let frame = render_environment_frame(&renderer, page, now, &night, day_level, 0.0)?;
            let filename = format!("{:02}-{}.png", index + 1, safe_name(&page.source_id));
            write_png(&directory.join(filename), &frame)?;
        }
        return Ok(());
    }
    if let Some((directory, count)) = args.frames {
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let page = selected_preview_page(&pages)?;
        for index in 0..count {
            let animation_seconds = index as f64 / fps;
            let frame = render_environment_frame(
                &renderer,
                page,
                now + animation_seconds,
                &night,
                day_level,
                animation_seconds,
            )?;
            write_png(&directory.join(format!("{index:04}.png")), &frame)?;
        }
        return Ok(());
    }

    install_stop_handlers()?;
    let _console = claim_console(Path::new("/dev/tty1"));
    if args.once {
        for (index, page) in pages.iter().enumerate() {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            let frame =
                render_environment_frame(&renderer, page, now_seconds(), &night, day_level, 0.0)?;
            write_framebuffer(
                &frame,
                Path::new("/dev/fb0"),
                Path::new("/sys/class/graphics/fb0"),
            )?;
            if index + 1 < pages.len() {
                let deadline = Instant::now() + Duration::from_secs_f64(rotate_seconds);
                if !sleep_until_or_stopped(deadline, &STOP_REQUESTED) {
                    break;
                }
            }
        }
        return Ok(());
    }

    let mut poller = PluginPoller::new(plugins);
    let mut rotation = PageRotation::default();
    let mut last_frame = vec![0; WIDTH * HEIGHT];
    let mut has_last_frame = false;
    let mut waiting_for_framebuffer = false;
    let mut next_frame = Instant::now();
    let monotonic_origin = Instant::now();
    let mut frame = vec![0; WIDTH * HEIGHT];
    let mut burn_scratch = vec![0; WIDTH * HEIGHT];
    let mut cached_pages = Vec::new();
    let mut scene_origins = HashMap::new();
    let mut page_refresh = -1.0;
    run_display_loop::<String>(&STOP_REQUESTED, || {
        let now_instant = Instant::now();
        if now_instant < next_frame && !sleep_until_or_stopped(next_frame, &STOP_REQUESTED) {
            return Ok(LoopAction::Stop);
        }
        if STOP_REQUESTED.load(Ordering::Relaxed) {
            return Ok(LoopAction::Stop);
        }
        let wall_time = now_seconds();
        let monotonic_now = monotonic_origin.elapsed().as_secs_f64();
        poller.poll(monotonic_now);
        if monotonic_now - page_refresh >= 1.0 {
            cached_pages = collect_pages(
                wall_time,
                &page_dir,
                &poller.active_pages(wall_time),
                Path::new(EXTRA_FILE),
            );
            page_refresh = monotonic_now;
        }
        cached_pages.retain(|page| page.is_fresh(wall_time));
        scene_origins.retain(|source, _| {
            cached_pages
                .iter()
                .any(|page| page.source_id == *source && page.is_scene())
        });
        let selected = rotation.select(&cached_pages, wall_time, rotate_seconds)?;
        let animation = selected.has_animation();
        let period = if animation {
            Duration::from_secs_f64(1.0 / fps)
        } else {
            Duration::from_secs(1)
        };
        renderer.render_into(
            &mut frame,
            &selected.data,
            if animation {
                page_animation_time(&mut scene_origins, selected, monotonic_now)
            } else {
                0.0
            },
        );
        let start = night
            .get("start")
            .and_then(Value::as_str)
            .unwrap_or("22:00");
        let end = night.get("end").and_then(Value::as_str).unwrap_or("07:00");
        let night_level = night
            .get("level")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(0.25);
        let blank = night.get("blank").and_then(Value::as_bool).unwrap_or(false);
        let factor = cloudkey_display::local_night_factor(
            wall_time,
            start,
            end,
            day_level,
            night_level,
            blank,
        )?;
        cloudkey_display::apply_brightness(&mut frame, factor);
        move_for_burn_in_with_scratch(&mut frame, &mut burn_scratch, wall_time, 30);
        if !has_last_frame || last_frame != frame {
            match write_framebuffer(
                &frame,
                Path::new("/dev/fb0"),
                Path::new("/sys/class/graphics/fb0"),
            ) {
                Ok(()) => {
                    std::mem::swap(&mut frame, &mut last_frame);
                    has_last_frame = true;
                    waiting_for_framebuffer = false;
                }
                Err(error) => {
                    if !waiting_for_framebuffer {
                        eprintln!("cloudkey-display: waiting for the framebuffer: {error}");
                        waiting_for_framebuffer = true;
                    }
                    has_last_frame = false;
                    next_frame = Instant::now() + Duration::from_secs(4);
                    return Ok(LoopAction::Continue);
                }
            }
        }
        next_frame += period;
        let after = Instant::now();
        if next_frame <= after {
            let late = after.duration_since(next_frame).as_secs_f64();
            let skips = (late / period.as_secs_f64()).floor() as u32 + 1;
            next_frame += period * skips;
        }
        Ok(LoopAction::Continue)
    })?;
    Ok(())
}

fn main() {
    let result = arguments().and_then(execute);
    if let Err(error) = result {
        eprintln!("cloudkey-display: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn service_loop_exits_when_stop_flag_is_set() {
        let stop_requested = AtomicBool::new(false);
        let mut frames = 0;
        run_display_loop(&stop_requested, || {
            frames += 1;
            stop_requested.store(true, Ordering::Relaxed);
            Ok::<_, ()>(LoopAction::Continue)
        })
        .unwrap();
        assert_eq!(frames, 1);
    }

    #[test]
    fn frame_wait_returns_promptly_when_stop_flag_is_set() {
        let stop_requested = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&stop_requested);
        let signal_thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            signal.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        assert!(!sleep_until_or_stopped(
            started + Duration::from_secs(1),
            &stop_requested
        ));
        signal_thread.join().unwrap();
        assert!(started.elapsed() < Duration::from_millis(250));
    }

    #[test]
    fn scene_time_continues_when_a_plugin_refreshes_its_page() {
        let raw = serde_json::json!({
            "version": 1,
            "title": "Scene",
            "ttl": 60,
            "scene": {"sprites": [], "scenes": [{"seconds": 10}]}
        });
        let first = cloudkey_display::validate_page(&raw, "plugin:scene", 1.0).unwrap();
        let refreshed = cloudkey_display::validate_page(&raw, "plugin:scene", 11.0).unwrap();
        let mut origins = HashMap::new();
        assert_eq!(page_animation_time(&mut origins, &first, 5.0), 0.0);
        assert_eq!(page_animation_time(&mut origins, &refreshed, 9.0), 4.0);
    }
}
