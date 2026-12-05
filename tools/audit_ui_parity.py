#!/usr/bin/env python3
"""Check the frozen public catalog inventory and report what still blocks parity."""

import argparse
from collections import Counter
import csv
from pathlib import Path
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]
LIBRARIES = {"Honest UI", "Nexus UI", "Kokonut UI", "BoardUI"}
COVERAGE = {"unmapped", "workflow-source", "verified", "excluded"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-full", action="store_true", help="fail if any in-scope row lacks Windows verification")
    args = parser.parse_args()

    with (ROOT / "docs" / "UI_PARITY_CATALOG.csv").open(newline="", encoding="utf-8") as file:
        rows = list(csv.DictReader(file))

    found = set()
    blockers = Counter()
    coverage = Counter()
    for row in rows:
        library = row["library"]
        url = row["public_reference_url"]
        key = (library, url)
        if library not in LIBRARIES or urlsplit(url).scheme != "https" or key in found:
            parser.error(f"Invalid or duplicate catalog reference {key}")
        found.add(key)
        status = row["coverage"]
        if status not in COVERAGE:
            parser.error(f"Invalid coverage for {url}")
        paths = row["source_paths"].split()
        if status in {"workflow-source", "verified"} and (
            not paths or any(not (ROOT / path).is_file() for path in paths)
        ):
            parser.error(f"Missing source evidence for {url}")
        coverage[(library, status)] += 1
        if row["project_scope"] != "outside-zero-ai" and (
            status != "verified" or row["windows_verification"] != "passed"
        ):
            blockers[library] += 1

    if {library for library, _ in found} != LIBRARIES:
        parser.error("A reference catalog is missing.")

    for library in sorted(LIBRARIES):
        details = ", ".join(f"{status}={coverage[(library, status)]}" for status in sorted(COVERAGE))
        print(f"{library}: {details}")
    print(f"{len(rows)} public references, {sum(blockers.values())} in-scope rows pending verification.")
    return int(args.require_full and bool(blockers))


if __name__ == "__main__":
    raise SystemExit(main())
