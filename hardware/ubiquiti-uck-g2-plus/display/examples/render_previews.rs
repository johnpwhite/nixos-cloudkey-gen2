use cloudkey_display::{validate_page, write_png, Renderer};
use serde_json::{json, Value};
use std::path::PathBuf;

fn main() -> Result<(), String> {
    let output = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/images"));
    std::fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let samples: [(&str, Value); 4] = [
        (
            "display-overview.png",
            json!({
                "version":1,"title":"System status","ttl":60,
                "items":[
                    {"label":"Link","value":"ready","icon":"network"},
                    {"label":"Uptime","value":"2d 04:15","icon":"clock"},
                    {"label":"Load","value":"0.12"},
                    {"label":"CPU","value":"44.2","unit":"C","icon":"thermometer"}
                ]
            }),
        ),
        (
            "display-resources.png",
            json!({
                "version":1,"title":"Resources","ttl":60,
                "items":[
                    {"label":"Memory","value":72,"unit":"%","bar":72,"icon":"battery"},
                    {"label":"Queue","value":8,"icon":"grid"},
                    {"label":"Temperature","value":41,"unit":"C","icon":"thermometer"},
                    {"label":"Services","value":"4 / 4","icon":"house"}
                ]
            }),
        ),
        (
            "display-alert.png",
            json!({
                "version":1,"title":"Attention","ttl":60,"alert":true,
                "items":[{"label":"Network","value":"offline","icon":"network"}]
            }),
        ),
        (
            "display-flow.png",
            json!({
                "version":1,"title":"Energy flow","ttl":60,
                "items":[
                    {"label":"Solar","value":"6.2","unit":"kW","icon":"sun"},
                    {"label":"House","value":"1.2","unit":"kW","icon":"house"},
                    {"label":"Grid","value":"0.0","unit":"kW","icon":"pylon"},
                    {"label":"Battery","value":83,"unit":"%","icon":"battery","bar":83}
                ],
                "flows":[{"from":0,"to":1,"level":40},{"from":0,"to":3,"level":100}]
            }),
        ),
    ];
    let renderer = Renderer::bundled();
    for (filename, raw) in samples {
        let page = validate_page(&raw, filename, 0.0)?;
        let pixels = renderer.render(&page, 0.0);
        let path = output.join(filename);
        write_png(&path, &pixels)?;
        println!("{}", path.display());
    }
    let scene_raw: Value =
        serde_json::from_str(include_str!("../../../../examples/scene-page.json"))
            .map_err(|error| error.to_string())?;
    let scene_page = validate_page(&scene_raw, "scene-world", 0.0)?;
    for (filename, time) in [
        ("display-scene-world.png", 2.2),
        ("display-scene-leave.png", 9.0),
        ("display-scene-podium.png", 20.0),
    ] {
        let pixels = renderer.render(&scene_page, time);
        let path = output.join(filename);
        write_png(&path, &pixels)?;
        println!("{}", path.display());
    }
    Ok(())
}
