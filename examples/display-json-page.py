#!/usr/bin/env python3
"""Print one JSON status page fetched from a URL."""

import argparse
import json
import sys
from urllib.request import Request, urlopen


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", help="URL that returns one version 1 display page")
    args = parser.parse_args()
    request = Request(args.url, headers={"Accept": "application/json"})
    with urlopen(request, timeout=5) as response:
        raw = response.read(65537)
    if len(raw) > 65536:
        raise ValueError("page response is larger than 64 KiB")
    page = json.loads(raw.decode("utf-8"))
    if not isinstance(page, dict):
        raise ValueError("page response must be a JSON object")
    json.dump(page, sys.stdout, separators=(",", ":"))
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as error:
        print(f"display-json-page: {error}", file=sys.stderr)
        raise SystemExit(1)
