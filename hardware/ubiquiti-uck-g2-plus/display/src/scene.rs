//! Data types and drawing code for animated scene pages.

use serde_json::Value;
use std::collections::HashMap;

use super::{fill_rect, put_pixel, set_pixel, Renderer, HEIGHT, WIDTH};

const MAX_SPRITES: usize = 32;
const MAX_SCENES: usize = 8;
const MAX_FRAMES: usize = 8;
const MAX_SCENE_SECONDS: f64 = 300.0;
const MAX_SCENE_TOTAL_SECONDS: f64 = 1800.0;
const MAX_COORDINATE: f64 = 4096.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub name: String,
    pub rows: Vec<String>,
    pub frames: Vec<Vec<String>>,
    pub fps: f64,
}

impl Sprite {
    fn frame(&self, seconds: f64) -> &[String] {
        let count = self.frames.len() + 1;
        let index = (seconds.max(0.0) * self.fps).floor() as usize % count;
        if index == 0 {
            &self.rows
        } else {
            &self.frames[index - 1]
        }
    }

    fn width(&self) -> usize {
        self.rows.first().map_or(0, String::len)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScenePage {
    pub seed: u32,
    pub sprites: Vec<Sprite>,
    pub scenes: Vec<Scene>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub seconds: f64,
    pub sky: Sky,
    pub layers: Vec<Layer>,
    pub actors: Vec<Actor>,
    pub particles: Vec<Emitter>,
    pub texts: Vec<SceneText>,
    pub columns: Vec<Column>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    pub fill: u8,
    pub stars: Vec<Star>,
    pub body: Option<Body>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Star {
    pub x: i32,
    pub y: i32,
    pub level: u8,
    pub period: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub sprite: String,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub sprite: String,
    pub y: i32,
    pub speed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorBehavior {
    Still,
    Walk,
    Jump,
    Bob,
    Swing,
    Enter,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkMode {
    Bounce,
    Across,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    pub sprite: String,
    pub label: Option<String>,
    pub x: f64,
    pub y: f64,
    pub behavior: ActorBehavior,
    pub speed: f64,
    pub walk_mode: WalkMode,
    pub range: Option<(f64, f64)>,
    pub target: Option<f64>,
    pub height: f64,
    pub amplitude: f64,
    pub period: f64,
    pub duration: f64,
    pub delay: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    Burst,
    Rain,
    Sparkle,
    Fountain,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub kind: ParticleKind,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub rate: f64,
    pub lifetime: f64,
    pub level: u8,
    pub gravity: f64,
    pub sprite: Option<String>,
    pub start: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEffect {
    None,
    SlideIn,
    Blink,
    Scroll,
    CountUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideSide {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneText {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub size: f32,
    pub effect: TextEffect,
    pub side: SlideSide,
    pub speed: f64,
    pub period: f64,
    pub duration: f64,
    pub level: u8,
    pub value: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub label: Option<String>,
    pub value: Option<u64>,
    pub level: u8,
    pub top: Option<String>,
}

fn obj<'a>(value: &'a Value, name: &str) -> Result<&'a serde_json::Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("scene {name} must be an object"))
}

fn array<'a>(object: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a [Value], String> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("scene {key} must be an array"))
}

fn optional_array<'a>(
    object: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<&'a [Value], String> {
    match object.get(key) {
        None => Ok(&[]),
        Some(Value::Array(values)) => Ok(values),
        Some(_) => Err(format!("scene {key} must be an array")),
    }
}

fn number(value: &Value, name: &str) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("scene {name} must be a finite number"))
}

fn field_number(
    object: &serde_json::Map<String, Value>,
    key: &str,
    default: Option<f64>,
    range: std::ops::RangeInclusive<f64>,
) -> Result<f64, String> {
    let value = match object.get(key) {
        Some(value) => number(value, key)?,
        None => default.ok_or_else(|| format!("scene {key} is required"))?,
    };
    if !range.contains(&value) {
        return Err(format!("scene {key} is out of range"));
    }
    Ok(value)
}

fn integer(
    object: &serde_json::Map<String, Value>,
    key: &str,
    default: Option<i64>,
    min: i64,
    max: i64,
) -> Result<i64, String> {
    let value = match object.get(key) {
        Some(value) => value
            .as_i64()
            .ok_or_else(|| format!("scene {key} must be an integer"))?,
        None => default.ok_or_else(|| format!("scene {key} is required"))?,
    };
    if !(min..=max).contains(&value) {
        return Err(format!("scene {key} is out of range"));
    }
    Ok(value)
}

fn text<'a>(
    object: &'a serde_json::Map<String, Value>,
    key: &str,
    required: bool,
    max: usize,
) -> Result<Option<&'a str>, String> {
    match object.get(key) {
        None if !required => Ok(None),
        None => Err(format!("scene {key} is required")),
        Some(Value::String(value)) if value.chars().count() <= max => Ok(Some(value)),
        Some(Value::String(_)) => Err(format!("scene {key} is too long")),
        Some(_) => Err(format!("scene {key} must be text")),
    }
}

fn rows(value: &Value, name: &str) -> Result<Vec<String>, String> {
    let rows = value
        .as_array()
        .ok_or_else(|| format!("scene sprite {name} rows must be an array"))?;
    if rows.is_empty() || rows.len() > 32 {
        return Err(format!("scene sprite {name} must have 1 to 32 rows"));
    }
    let mut parsed = Vec::with_capacity(rows.len());
    let mut width = None;
    for row in rows {
        let row = row
            .as_str()
            .ok_or_else(|| format!("scene sprite {name} rows must be text"))?;
        if row.is_empty() || row.len() > 32 {
            return Err(format!(
                "scene sprite {name} rows must be 1 to 32 pixels wide"
            ));
        }
        if width.is_some_and(|expected| expected != row.len()) {
            return Err(format!("scene sprite {name} rows must have equal length"));
        }
        if !row
            .bytes()
            .all(|pixel| pixel == b'.' || pixel.is_ascii_digit() || (b'a'..=b'f').contains(&pixel))
        {
            return Err(format!(
                "scene sprite {name} has an invalid pixel character"
            ));
        }
        width = Some(row.len());
        parsed.push(row.to_owned());
    }
    Ok(parsed)
}

fn require_sprite(sprites: &HashMap<String, usize>, name: &str) -> Result<(), String> {
    if sprites.contains_key(name) {
        Ok(())
    } else {
        Err(format!("scene uses unknown sprite {name}"))
    }
}

pub fn parse_scene(value: &Value) -> Result<ScenePage, String> {
    let root = obj(value, "page")?;
    let seed = integer(root, "seed", Some(1), 0, u32::MAX as i64)? as u32;
    let raw_sprites = optional_array(root, "sprites")?;
    if raw_sprites.len() > MAX_SPRITES {
        return Err(format!("scene may contain at most {MAX_SPRITES} sprites"));
    }
    let mut sprites = Vec::with_capacity(raw_sprites.len());
    let mut sprite_indexes = HashMap::with_capacity(raw_sprites.len());
    for raw in raw_sprites {
        let entry = obj(raw, "sprite")?;
        let name = text(entry, "name", true, 32)?.unwrap_or_default();
        if name.is_empty() || sprite_indexes.contains_key(name) {
            return Err("scene sprite names must be unique and non-empty".into());
        }
        let bitmap = rows(
            entry
                .get("rows")
                .ok_or_else(|| format!("scene sprite {name} rows are required"))?,
            name,
        )?;
        let raw_frames = optional_array(entry, "frames")?;
        if raw_frames.len() > MAX_FRAMES {
            return Err(format!(
                "scene sprite {name} may have at most {MAX_FRAMES} extra frames"
            ));
        }
        let mut frames = Vec::with_capacity(raw_frames.len());
        for raw_frame in raw_frames {
            let frame = rows(raw_frame, name)?;
            if frame.len() != bitmap.len() || frame[0].len() != bitmap[0].len() {
                return Err(format!("scene sprite {name} frames must match its size"));
            }
            frames.push(frame);
        }
        let fps = field_number(entry, "fps", Some(4.0), 0.1..=30.0)?;
        sprite_indexes.insert(name.to_owned(), sprites.len());
        sprites.push(Sprite {
            name: name.to_owned(),
            rows: bitmap,
            frames,
            fps,
        });
    }

    let raw_scenes = array(root, "scenes")?;
    if raw_scenes.is_empty() || raw_scenes.len() > MAX_SCENES {
        return Err(format!("scene must contain 1 to {MAX_SCENES} scenes"));
    }
    let mut scenes = Vec::with_capacity(raw_scenes.len());
    let mut total_seconds = 0.0;
    for raw_scene in raw_scenes {
        let entry = obj(raw_scene, "entry")?;
        let seconds = field_number(entry, "seconds", None, 1.0..=MAX_SCENE_SECONDS)?;
        total_seconds += seconds;
        if total_seconds > MAX_SCENE_TOTAL_SECONDS {
            return Err("scene total duration is too long".into());
        }
        let sky = parse_sky(entry.get("sky"), &sprite_indexes)?;
        let mut layers = Vec::new();
        let raw_layers = optional_array(entry, "layers")?;
        if raw_layers.len() > 8 {
            return Err("scene may contain at most eight layers".into());
        }
        for raw in raw_layers {
            let layer = obj(raw, "layer")?;
            let sprite = text(layer, "sprite", true, 32)?.unwrap_or_default();
            require_sprite(&sprite_indexes, sprite)?;
            layers.push(Layer {
                sprite: sprite.to_owned(),
                y: integer(
                    layer,
                    "y",
                    None,
                    -(MAX_COORDINATE as i64),
                    MAX_COORDINATE as i64,
                )? as i32,
                speed: field_number(layer, "speed", Some(0.0), -64.0..=64.0)?,
            });
        }
        let mut actors = Vec::new();
        let raw_actors = optional_array(entry, "actors")?;
        if raw_actors.len() > 16 {
            return Err("scene may contain at most sixteen actors".into());
        }
        for raw in raw_actors {
            let actor = obj(raw, "actor")?;
            let sprite = text(actor, "sprite", true, 32)?.unwrap_or_default();
            require_sprite(&sprite_indexes, sprite)?;
            let behavior = match text(actor, "behavior", true, 16)?.unwrap_or_default() {
                "still" => ActorBehavior::Still,
                "walk" => ActorBehavior::Walk,
                "jump" => ActorBehavior::Jump,
                "bob" => ActorBehavior::Bob,
                "swing" => ActorBehavior::Swing,
                "enter" => ActorBehavior::Enter,
                "leave" => ActorBehavior::Leave,
                _ => return Err("scene actor behavior is not supported".into()),
            };
            let label = text(actor, "label", false, 32)?.map(str::to_owned);
            let range = match actor.get("range") {
                None => None,
                Some(Value::Array(values)) if values.len() == 2 => {
                    let min = number(&values[0], "actor range")?;
                    let max = number(&values[1], "actor range")?;
                    if min < -MAX_COORDINATE || max > MAX_COORDINATE || max <= min {
                        return Err("scene actor range is invalid".into());
                    }
                    Some((min, max))
                }
                Some(_) => return Err("scene actor range must contain two numbers".into()),
            };
            let mode = match text(actor, "walk_mode", false, 16)?.unwrap_or("bounce") {
                "bounce" => WalkMode::Bounce,
                "across" => WalkMode::Across,
                _ => return Err("scene actor walk_mode must be bounce or across".into()),
            };
            let target = actor
                .get("target")
                .map(|value| number(value, "actor target"))
                .transpose()?;
            if target.is_some_and(|value| !(-MAX_COORDINATE..=MAX_COORDINATE).contains(&value)) {
                return Err("scene actor target is out of range".into());
            }
            if matches!(behavior, ActorBehavior::Enter | ActorBehavior::Leave) && target.is_none() {
                return Err("scene enter and leave actors need a target".into());
            }
            let speed = field_number(actor, "speed", Some(12.0), -64.0..=64.0)?;
            if matches!(behavior, ActorBehavior::Enter | ActorBehavior::Leave) && speed == 0.0 {
                return Err("scene enter and leave actors need a non-zero speed".into());
            }
            actors.push(Actor {
                sprite: sprite.to_owned(),
                label,
                x: field_number(actor, "x", None, -MAX_COORDINATE..=MAX_COORDINATE)?,
                y: field_number(actor, "y", None, -MAX_COORDINATE..=MAX_COORDINATE)?,
                behavior,
                speed,
                walk_mode: mode,
                range,
                target,
                height: field_number(actor, "height", Some(8.0), 0.0..=60.0)?,
                amplitude: field_number(actor, "amplitude", Some(2.0), 0.0..=20.0)?,
                period: field_number(actor, "period", Some(1.5), 0.1..=30.0)?,
                duration: field_number(actor, "duration", Some(1.0), 0.1..=30.0)?,
                delay: field_number(actor, "delay", Some(0.0), 0.0..=MAX_SCENE_SECONDS)?,
            });
        }
        let mut particles = Vec::new();
        let raw_particles = optional_array(entry, "particles")?;
        if raw_particles.len() > 8 {
            return Err("scene may contain at most eight particle emitters".into());
        }
        for raw in raw_particles {
            let emitter = obj(raw, "particle emitter")?;
            let kind = match text(emitter, "kind", true, 16)?.unwrap_or_default() {
                "burst" => ParticleKind::Burst,
                "rain" => ParticleKind::Rain,
                "sparkle" => ParticleKind::Sparkle,
                "fountain" => ParticleKind::Fountain,
                _ => return Err("scene particle kind is not supported".into()),
            };
            let sprite = text(emitter, "sprite", false, 32)?.map(str::to_owned);
            if let Some(name) = &sprite {
                require_sprite(&sprite_indexes, name)?;
                let bitmap = &sprites[sprite_indexes[name]];
                if bitmap.width() > 4 || bitmap.rows.len() > 4 {
                    return Err("scene particle sprites must be at most 4 by 4 pixels".into());
                }
            }
            let rate_max = if kind == ParticleKind::Burst {
                64.0
            } else {
                24.0
            };
            particles.push(Emitter {
                kind,
                x: field_number(emitter, "x", None, -MAX_COORDINATE..=MAX_COORDINATE)?,
                y: field_number(emitter, "y", None, -MAX_COORDINATE..=MAX_COORDINATE)?,
                width: field_number(emitter, "width", Some(0.0), 0.0..=WIDTH as f64)?,
                rate: field_number(emitter, "rate", None, 0.1..=rate_max)?,
                lifetime: field_number(emitter, "lifetime", None, 0.1..=10.0)?,
                level: integer(emitter, "level", Some(12), 0, 15)? as u8,
                gravity: field_number(emitter, "gravity", Some(8.0), -80.0..=80.0)?,
                sprite,
                start: field_number(emitter, "start", Some(0.0), 0.0..=MAX_SCENE_SECONDS)?,
            });
        }
        let mut texts = Vec::new();
        let raw_texts = optional_array(entry, "texts")?;
        if raw_texts.len() > 8 {
            return Err("scene may contain at most eight text entries".into());
        }
        for raw in raw_texts {
            let item = obj(raw, "text entry")?;
            let value_text = text(item, "text", false, 256)?.map(str::to_owned);
            let raw_value = match item.get("value") {
                Some(value) => value
                    .as_u64()
                    .filter(|value| *value <= 999_999_999)
                    .ok_or("scene text value must be an integer from 0 to 999999999")?,
                None => 0,
            };
            let effect = match text(item, "effect", false, 16)?.unwrap_or("none") {
                "none" => TextEffect::None,
                "slide-in" => TextEffect::SlideIn,
                "blink" => TextEffect::Blink,
                "scroll" => TextEffect::Scroll,
                "count-up" => TextEffect::CountUp,
                _ => return Err("scene text effect is not supported".into()),
            };
            if item.contains_key("value") && effect != TextEffect::CountUp {
                return Err("scene text value is only valid for count-up".into());
            }
            if effect == TextEffect::CountUp && item.get("value").and_then(Value::as_u64).is_none()
            {
                return Err("scene count-up text needs an unsigned integer value".into());
            }
            let side = match text(item, "side", false, 8)?.unwrap_or("left") {
                "left" => SlideSide::Left,
                "right" => SlideSide::Right,
                _ => return Err("scene text side must be left or right".into()),
            };
            if value_text.is_none() && effect != TextEffect::CountUp {
                return Err("scene text needs text".into());
            }
            texts.push(SceneText {
                text: value_text.unwrap_or_default(),
                x: integer(
                    item,
                    "x",
                    None,
                    -(MAX_COORDINATE as i64),
                    MAX_COORDINATE as i64,
                )? as i32,
                y: integer(
                    item,
                    "y",
                    None,
                    -(MAX_COORDINATE as i64),
                    MAX_COORDINATE as i64,
                )? as i32,
                size: field_number(item, "size", Some(8.0), 4.0..=16.0)? as f32,
                effect,
                side,
                speed: field_number(item, "speed", Some(16.0), -64.0..=64.0)?,
                period: field_number(item, "period", Some(1.0), 0.1..=30.0)?,
                duration: field_number(item, "duration", Some(1.0), 0.1..=30.0)?,
                level: integer(item, "level", Some(15), 0, 15)? as u8,
                value: raw_value,
            });
        }
        let mut columns = Vec::new();
        let raw_columns = optional_array(entry, "columns")?;
        if raw_columns.len() > 8 {
            return Err("scene may contain at most eight columns".into());
        }
        for raw in raw_columns {
            let column = obj(raw, "column")?;
            let label = text(column, "label", false, 32)?.map(str::to_owned);
            let value = match column.get("value") {
                None => None,
                Some(value) => Some(
                    value
                        .as_u64()
                        .filter(|value| *value <= 999_999_999)
                        .ok_or("scene column value must be an integer from 0 to 999999999")?,
                ),
            };
            let top = text(column, "top", false, 32)?.map(str::to_owned);
            if let Some(name) = &top {
                require_sprite(&sprite_indexes, name)?;
            }
            columns.push(Column {
                x: integer(
                    column,
                    "x",
                    None,
                    -(MAX_COORDINATE as i64),
                    MAX_COORDINATE as i64,
                )? as i32,
                y: integer(
                    column,
                    "y",
                    None,
                    -(MAX_COORDINATE as i64),
                    MAX_COORDINATE as i64,
                )? as i32,
                width: integer(column, "width", None, 1, WIDTH as i64)? as i32,
                height: integer(column, "height", None, 1, HEIGHT as i64)? as i32,
                label,
                value,
                level: integer(column, "level", Some(12), 0, 15)? as u8,
                top,
            });
        }
        scenes.push(Scene {
            seconds,
            sky,
            layers,
            actors,
            particles,
            texts,
            columns,
        });
    }
    Ok(ScenePage {
        seed,
        sprites,
        scenes,
    })
}

fn parse_sky(raw: Option<&Value>, sprites: &HashMap<String, usize>) -> Result<Sky, String> {
    let Some(raw) = raw else {
        return Ok(Sky {
            fill: 0,
            stars: Vec::new(),
            body: None,
        });
    };
    let sky = obj(raw, "sky")?;
    let mut stars = Vec::new();
    let raw_stars = optional_array(sky, "stars")?;
    if raw_stars.len() > 16 {
        return Err("scene sky may contain at most sixteen stars".into());
    }
    for raw_star in raw_stars {
        let star = obj(raw_star, "star")?;
        stars.push(Star {
            x: integer(star, "x", None, -4096, 4096)? as i32,
            y: integer(star, "y", None, -4096, 4096)? as i32,
            level: integer(star, "level", Some(12), 0, 15)? as u8,
            period: field_number(star, "period", Some(1.5), 0.1..=30.0)?,
        });
    }
    let body = match sky.get("body") {
        None => None,
        Some(raw_body) => {
            let body = obj(raw_body, "body")?;
            let sprite = text(body, "sprite", true, 32)?.unwrap_or_default();
            require_sprite(sprites, sprite)?;
            Some(Body {
                sprite: sprite.to_owned(),
                x: integer(body, "x", None, -4096, 4096)? as i32,
                y: integer(body, "y", None, -4096, 4096)? as i32,
            })
        }
    };
    Ok(Sky {
        fill: integer(sky, "fill", Some(0), 0, 15)? as u8,
        stars,
        body,
    })
}

fn find_sprite<'a>(scene: &'a ScenePage, name: &str) -> &'a Sprite {
    // Page validation checks every sprite name before rendering.
    scene
        .sprites
        .iter()
        .find(|sprite| sprite.name == name)
        .expect("validated scene sprite")
}

pub fn render_scene(renderer: &Renderer, pixels: &mut [u8], page: &ScenePage, time_seconds: f64) {
    let time = if time_seconds.is_finite() {
        time_seconds.max(0.0)
    } else {
        0.0
    };
    let total: f64 = page.scenes.iter().map(|scene| scene.seconds).sum();
    let mut local_time = time.rem_euclid(total);
    let mut scene_index = 0usize;
    for (index, scene) in page.scenes.iter().enumerate() {
        if local_time < scene.seconds {
            scene_index = index;
            break;
        }
        local_time -= scene.seconds;
    }
    let scene = &page.scenes[scene_index];
    pixels.fill(scene.sky.fill * 17);
    let seed = page.seed as u64 ^ (scene_index as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);

    if let Some(body) = &scene.sky.body {
        draw_sprite(
            pixels,
            find_sprite(page, &body.sprite),
            local_time,
            body.x,
            body.y,
            1.0,
        );
    }
    for (index, star) in scene.sky.stars.iter().enumerate() {
        let phase = (local_time / star.period + index as f64 * 0.371).rem_euclid(1.0);
        let twinkle = 0.45 + 0.55 * (phase * std::f64::consts::PI).sin().abs();
        put_pixel(
            pixels,
            star.x,
            star.y,
            (star.level as f64 * 17.0 * twinkle).round() as u8,
        );
    }
    for layer in &scene.layers {
        draw_tiled_layer(pixels, find_sprite(page, &layer.sprite), local_time, layer);
    }
    for column in &scene.columns {
        draw_column(pixels, page, scene, column, local_time);
    }
    for actor in &scene.actors {
        draw_actor(pixels, page, actor, local_time);
    }
    for (index, emitter) in scene.particles.iter().enumerate() {
        draw_emitter(pixels, page, emitter, local_time, seed, index);
    }
    for item in &scene.texts {
        draw_scene_text(renderer, pixels, item, local_time, scene.seconds);
    }
    for column in &scene.columns {
        draw_column_text(renderer, pixels, scene, column, local_time);
    }
    for actor in &scene.actors {
        draw_actor_label(renderer, pixels, page, actor, local_time);
    }
}

fn draw_sprite(pixels: &mut [u8], sprite: &Sprite, time: f64, x: i32, y: i32, opacity: f64) {
    let rows = sprite.frame(time);
    for (row_index, row) in rows.iter().enumerate() {
        for (column_index, pixel) in row.bytes().enumerate() {
            if pixel == b'.' {
                continue;
            }
            let level = match pixel {
                b'0'..=b'9' => pixel - b'0',
                b'a'..=b'f' => pixel - b'a' + 10,
                _ => 0,
            };
            set_pixel(
                pixels,
                x + column_index as i32,
                y + row_index as i32,
                (level as f64 * 17.0 * opacity.clamp(0.0, 1.0)).round() as u8,
            );
        }
    }
}

fn draw_tiled_layer(pixels: &mut [u8], sprite: &Sprite, time: f64, layer: &Layer) {
    let width = sprite.width() as i32;
    if width <= 0 {
        return;
    }
    let offset = (time * layer.speed).rem_euclid(width as f64).round() as i32;
    let mut x = -offset;
    while x < WIDTH as i32 {
        draw_sprite(pixels, sprite, time, x, layer.y, 1.0);
        x += width;
    }
}

fn actor_pose(actor: &Actor, width: f64, time: f64) -> Option<(f64, f64, f64)> {
    if time < actor.delay {
        return None;
    }
    let elapsed = time - actor.delay;
    let mut x = actor.x;
    let mut y = actor.y;
    let mut opacity = 1.0;
    match actor.behavior {
        ActorBehavior::Still | ActorBehavior::Swing => {}
        ActorBehavior::Walk => match actor.walk_mode {
            WalkMode::Across => {
                let span = WIDTH as f64 + width;
                x = (actor.x + width + actor.speed * elapsed).rem_euclid(span) - width;
            }
            WalkMode::Bounce => {
                let (min, max) = actor
                    .range
                    .unwrap_or((0.0, (WIDTH as f64 - width).max(0.0)));
                let span = (max - min).max(0.001);
                let phase = (actor.x - min + actor.speed * elapsed).rem_euclid(span * 2.0);
                x = if phase <= span {
                    min + phase
                } else {
                    max - (phase - span)
                };
            }
        },
        ActorBehavior::Jump => {
            y -= actor.height * (elapsed * std::f64::consts::PI / actor.period).sin().abs();
        }
        ActorBehavior::Bob => {
            y -= actor.amplitude * (elapsed * std::f64::consts::TAU / actor.period).sin();
        }
        ActorBehavior::Enter => {
            let progress = (elapsed / actor.duration).clamp(0.0, 1.0);
            let distance = actor.target.unwrap_or(actor.x) - actor.x;
            x += distance.signum() * (actor.speed.abs() * elapsed).min(distance.abs());
            opacity = progress;
        }
        ActorBehavior::Leave => {
            let distance = actor.target.unwrap_or(actor.x) - actor.x;
            let travel_seconds = distance.abs() / actor.speed.abs().max(0.1);
            let fade_seconds = actor.duration.max(travel_seconds);
            let progress = elapsed / fade_seconds;
            if progress >= 1.0 {
                return None;
            }
            x += distance.signum() * (actor.speed.abs() * elapsed).min(distance.abs());
            opacity = 1.0 - progress;
        }
    }
    (opacity > 0.0).then_some((x, y, opacity))
}

fn draw_actor(pixels: &mut [u8], page: &ScenePage, actor: &Actor, time: f64) {
    let sprite = find_sprite(page, &actor.sprite);
    let width = sprite.width() as f64;
    let Some((x, y, opacity)) = actor_pose(actor, width, time) else {
        return;
    };
    draw_sprite(
        pixels,
        sprite,
        time,
        x.round() as i32,
        y.round() as i32,
        opacity,
    );
}

fn draw_actor_label(
    renderer: &Renderer,
    pixels: &mut [u8],
    page: &ScenePage,
    actor: &Actor,
    time: f64,
) {
    if let Some(label) = &actor.label {
        let sprite = find_sprite(page, &actor.sprite);
        let Some((x, y, opacity)) = actor_pose(actor, sprite.width() as f64, time) else {
            return;
        };
        let width = sprite.width() as f64;
        let label_width = renderer.scene_text_width(6.0, label) as f64;
        let label_x = (x + (width - label_width) / 2.0).round() as i32;
        renderer.draw_scene_text(
            pixels,
            6.0,
            label_x,
            (y - 7.0).round() as i32,
            label,
            (255.0 * opacity) as u8,
        );
    }
}

fn draw_emitter(
    pixels: &mut [u8],
    page: &ScenePage,
    emitter: &Emitter,
    time: f64,
    seed: u64,
    emitter_index: usize,
) {
    let elapsed = time - emitter.start;
    if elapsed < 0.0 {
        return;
    }
    let (first, last) = if emitter.kind == ParticleKind::Burst {
        (0u64, emitter.rate.ceil() as u64 - 1)
    } else {
        let last = (elapsed * emitter.rate).floor() as u64;
        let visible = (emitter.lifetime * emitter.rate).ceil() as u64;
        (last.saturating_sub(visible), last)
    };
    for particle_index in first..=last {
        let birth = if emitter.kind == ParticleKind::Burst {
            emitter.start
        } else {
            emitter.start + particle_index as f64 / emitter.rate
        };
        let age = time - birth;
        if age < 0.0 || age >= emitter.lifetime {
            continue;
        }
        let random = random_values(seed, emitter_index, particle_index);
        let origin_x = emitter.x + random[0] * emitter.width;
        let mut x = origin_x;
        let mut y = emitter.y;
        let opacity = match emitter.kind {
            ParticleKind::Burst => {
                let angle = random[1] * std::f64::consts::TAU;
                let speed = 4.0 + random[2] * 14.0;
                x += angle.cos() * speed * age;
                y += angle.sin() * speed * age + 0.5 * emitter.gravity * age * age;
                1.0 - age / emitter.lifetime
            }
            ParticleKind::Rain => {
                x += (random[1] - 0.5) * 4.0 * age;
                y += (5.0 + random[2] * 5.0) * age + 0.5 * emitter.gravity * age * age;
                1.0 - age / emitter.lifetime * 0.4
            }
            ParticleKind::Fountain => {
                let angle = -std::f64::consts::FRAC_PI_2 + (random[1] - 0.5) * 1.5;
                let speed = 8.0 + random[2] * 18.0;
                x += angle.cos() * speed * age;
                y += angle.sin() * speed * age + 0.5 * emitter.gravity * age * age;
                1.0 - age / emitter.lifetime
            }
            ParticleKind::Sparkle => {
                y += (random[1] - 0.5) * 2.0;
                (age * 8.0 + random[2] * std::f64::consts::TAU).sin().abs()
            }
        };
        if let Some(sprite_name) = &emitter.sprite {
            draw_sprite(
                pixels,
                find_sprite(page, sprite_name),
                time,
                x.round() as i32,
                y.round() as i32,
                opacity,
            );
        } else {
            let grey = (emitter.level as f64 * 17.0 * opacity).round() as u8;
            set_pixel(pixels, x.round() as i32, y.round() as i32, grey);
        }
    }
}

fn random_values(seed: u64, emitter: usize, particle: u64) -> [f64; 3] {
    let mut state = seed
        ^ (emitter as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ particle.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let mut values = [0.0; 3];
    for value in &mut values {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        *value = (mixed >> 11) as f64 / ((1u64 << 53) as f64);
    }
    values
}

fn column_text_offset(column: &Column) -> i32 {
    match (column.label.is_some(), column.value.is_some()) {
        (true, true) => 15,
        (true, false) => 7,
        (false, true) => 8,
        (false, false) => 0,
    }
}

fn draw_column(pixels: &mut [u8], page: &ScenePage, scene: &Scene, column: &Column, time: f64) {
    let progress = (time / scene.seconds).clamp(0.0, 1.0);
    let height = (column.height as f64 * progress).round() as i32;
    if height > 0 {
        fill_clipped(
            pixels,
            column.x,
            column.y - height,
            column.x + column.width - 1,
            column.y - 1,
            column.level * 17,
        );
    }
    if let Some(top) = &column.top {
        let sprite = find_sprite(page, top);
        let top_y = column.y - height;
        let text_offset = column_text_offset(column);
        draw_sprite(
            pixels,
            sprite,
            time,
            column.x + (column.width - sprite.width() as i32) / 2,
            top_y - text_offset - sprite.rows.len() as i32,
            1.0,
        );
    }
}

fn draw_column_text(
    renderer: &Renderer,
    pixels: &mut [u8],
    scene: &Scene,
    column: &Column,
    time: f64,
) {
    if column.label.is_none() && column.value.is_none() {
        return;
    }
    let progress = (time / scene.seconds).clamp(0.0, 1.0);
    let height = (column.height as f64 * progress).round() as i32;
    let top_y = column.y - height;
    let center_x = column.x + column.width / 2;

    if let Some(label) = &column.label {
        let width = renderer.scene_text_width(6.0, label).round() as i32;
        let y = top_y - if column.value.is_some() { 15 } else { 7 };
        renderer.draw_scene_text(pixels, 6.0, center_x - width / 2, y, label, 255);
    }
    if let Some(value) = column.value {
        let current = (value as f64 * progress).round() as u64;
        let mut buffer = [0; 26];
        let formatted = format_thousands(current, &mut buffer);
        let width = renderer.scene_text_width(8.0, formatted).round() as i32;
        renderer.draw_scene_text(pixels, 8.0, center_x - width / 2, top_y - 8, formatted, 255);
    }
}

fn fill_clipped(pixels: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, grey: u8) {
    let left = x0.min(x1).clamp(0, WIDTH as i32 - 1);
    let right = x0.max(x1).clamp(0, WIDTH as i32 - 1);
    let top = y0.min(y1).clamp(0, HEIGHT as i32 - 1);
    let bottom = y0.max(y1).clamp(0, HEIGHT as i32 - 1);
    if x0.max(x1) < 0 || x0.min(x1) >= WIDTH as i32 || y0.max(y1) < 0 || y0.min(y1) >= HEIGHT as i32
    {
        return;
    }
    fill_rect(pixels, left, top, right, bottom, grey);
}

fn draw_scene_text(
    renderer: &Renderer,
    pixels: &mut [u8],
    item: &SceneText,
    time: f64,
    scene_seconds: f64,
) {
    let mut x = item.x;
    let mut count_buffer = [0; 26];
    let mut count_text = None;
    match item.effect {
        TextEffect::None => {}
        TextEffect::SlideIn => {
            let progress = (time / item.duration).clamp(0.0, 1.0);
            let width = renderer.scene_text_width(item.size, &item.text).ceil() as i32;
            x = match item.side {
                SlideSide::Left => (item.x as f64
                    - (width + item.x).max(0) as f64 * (1.0 - progress))
                    .round() as i32,
                SlideSide::Right => (item.x as f64
                    + (WIDTH as i32 - item.x).max(0) as f64 * (1.0 - progress))
                    .round() as i32,
            };
        }
        TextEffect::Blink => {
            if (time.rem_euclid(item.period) / item.period) >= 0.5 {
                return;
            }
        }
        TextEffect::Scroll => {
            let width = renderer.scene_text_width(item.size, &item.text).ceil() as i32;
            let span = (WIDTH as i32 + width).max(1);
            let movement = (time * item.speed).rem_euclid(span as f64).round() as i32;
            x = item.x - movement;
            if x < -width {
                x += span;
            }
            if x >= WIDTH as i32 {
                x -= span;
            }
        }
        TextEffect::CountUp => {
            let current =
                (item.value as f64 * (time / scene_seconds).clamp(0.0, 1.0)).round() as u64;
            count_text = Some(format_thousands(current, &mut count_buffer));
        }
    }
    let value = count_text.unwrap_or(&item.text);
    renderer.draw_scene_text(pixels, item.size, x, item.y, value, item.level * 17);
}

fn format_thousands(value: u64, buffer: &mut [u8; 26]) -> &str {
    let mut value = value;
    let mut position = buffer.len();
    let mut digits = 0;
    loop {
        position -= 1;
        buffer[position] = b'0' + (value % 10) as u8;
        value /= 10;
        digits += 1;
        if value == 0 {
            break;
        }
        if digits % 3 == 0 {
            position -= 1;
            buffer[position] = b',';
        }
    }
    std::str::from_utf8(&buffer[position..]).expect("formatted number uses ASCII")
}
