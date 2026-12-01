from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from cloudkey_display import render_page, validate_page


OUTPUT = Path(__file__).resolve().parents[4] / "docs" / "images"

SAMPLES = {
    "display-overview.png": {
        "version": 1,
        "title": "System status",
        "ttl": 60,
        "items": [
            {"label": "Link", "value": "ready", "icon": "network"},
            {"label": "Uptime", "value": "2d 04:15", "icon": "clock"},
            {"label": "Load", "value": "0.12"},
            {"label": "CPU", "value": "44.2", "unit": "C", "icon": "thermometer"},
        ],
    },
    "display-resources.png": {
        "version": 1,
        "title": "Resources",
        "ttl": 60,
        "items": [
            {"label": "Memory", "value": 72, "unit": "%", "bar": 72, "icon": "battery"},
            {"label": "Queue", "value": 8, "icon": "grid"},
            {"label": "Temperature", "value": 41, "unit": "C", "icon": "thermometer"},
            {"label": "Services", "value": "4 / 4", "icon": "house"},
        ],
    },
    "display-alert.png": {
        "version": 1,
        "title": "Attention",
        "ttl": 60,
        "alert": True,
        "items": [{"label": "Network", "value": "offline", "icon": "network"}],
    },
}


def main():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    for filename, page_data in SAMPLES.items():
        page = validate_page(page_data, filename, 0)
        render_page(page).save(OUTPUT / filename)
        print(OUTPUT / filename)


if __name__ == "__main__":
    main()
