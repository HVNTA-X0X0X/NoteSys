#!/usr/bin/env python3
"""Check NoteSys source, bundled assets, workspace consistency, and single-source release version."""
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:
    tomllib = None

ROOT = Path(__file__).resolve().parents[1]
errors = []


def read_cargo_version(path: Path) -> str:
    text = path.read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(text)["package"]["version"]
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', text)
    return m.group(1) if m else ""


def read_workspace_members(path: Path) -> list[str]:
    text = path.read_text(encoding="utf-8")
    if tomllib is not None:
        return list(tomllib.loads(text).get("workspace", {}).get("members", []))
    m = re.search(r'(?ms)^\[workspace\].*?members\s*=\s*\[(.*?)\]', text)
    return re.findall(r'"([^"]+)"', m.group(1)) if m else []


variants = []
for variant in ("stroke", "duo", "contrast"):
    icons = list((ROOT / "assets/icons_dooicons" / variant).glob("*.svg"))
    variants.append({icon.name for icon in icons})
    for icon in icons:
        try:
            svg = ET.parse(icon).getroot()
            if svg.tag != "{http://www.w3.org/2000/svg}svg" or svg.get("viewBox") != "0 0 24 24" or not len(svg):
                errors.append(f"Invalid icon layout: {icon.relative_to(ROOT)}")
        except ET.ParseError as error:
            errors.append(f"{icon.relative_to(ROOT)}: {error}")
if len(variants[0]) != 56 or any(names != variants[0] for names in variants[1:]):
    errors.append("Expected the same 56 SVG names in each Dooicons variant.")

for removed in (
    "studio", "src/ui/studio_editors.rs", "src/ui/studio_windows.rs",
    "src/ui/craft_suite.rs", "src/engine/craft_bridge.rs", "src/engine/craft_updater.rs",
    "src/ui/liquid_glass.rs", "src/ui/glass_thumb.rs", "src/ui/mica.rs",
    "assets/fonts/LICENSE-Inter-OFL.txt", "docs/licenses/rust-glass",
    "tools/studio_installer.py", "build_installer.ps1",
    "src/ui/productivity.rs", "src/ui/skykeep_sqlite.rs", "src/engine/vaultite.rs",
):
    if (ROOT / removed).exists():
        errors.append(f"Removed path is present: {removed}")

for filename in ("NoteSysSans-Regular.ttf", "NoteSysSans-SemiBold.ttf", "JetBrainsMono.ttf"):
    if not (ROOT / "assets/fonts" / filename).is_file():
        errors.append(f"Bundled font missing: {filename}")

for crate in (ROOT / "crates").glob("notesys-*"):
    for source in (crate / "src").rglob("*.rs"):
        production = source.read_text(encoding="utf-8").split("#[cfg(test)]", 1)[0]
        if re.search(r"\.(unwrap|expect)\s*\(", production):
            errors.append(f"Unchecked result in {source.relative_to(ROOT)}")

version = read_cargo_version(ROOT / "Cargo.toml")
members = read_workspace_members(ROOT / "Cargo.toml")
if not version or "crates/notesys-print" not in members:
    errors.append("Cargo.toml must declare a valid package.version and the notesys-print workspace member.")

for sub in ("crates/notesys-print/Cargo.toml", "crates/notesys-setup/Cargo.toml"):
    sub_v = read_cargo_version(ROOT / sub)
    if sub_v != version:
        errors.append(f"{sub} version {sub_v!r} != root Cargo.toml {version!r}")

rc_text = (ROOT / "assets/brand/notesys.rc").read_text(encoding="utf-8")
if f'"{version}\\0"' not in rc_text:
    errors.append(f"assets/brand/notesys.rc does not match Cargo.toml version {version}")

iss_text = (ROOT / "installer/NoteSys.iss").read_text(encoding="utf-8")
if f'AppVersion "{version}"' not in iss_text:
    errors.append(f"installer/NoteSys.iss does not match Cargo.toml version {version}")

agents_first = (ROOT / "AGENTS.md").read_text(encoding="utf-8").splitlines()[0]
if f"v{version}" not in agents_first:
    errors.append(f"AGENTS.md header ({agents_first!r}) does not match Cargo.toml version v{version}")

readme_text = (ROOT / "README.md").read_text(encoding="utf-8")
if f"v{version}" not in readme_text:
    errors.append(f"README.md does not mention current version v{version}")

root_toml = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
if '"glow"' in root_toml:
    errors.append("Cargo.toml must not re-enable legacy `glow` feature (NoteSys v0.6.0 is pure WGPU).")

for required in ("installer/NoteSys.iss", "scripts/build_v38.ps1"):
    if not (ROOT / required).is_file():
        errors.append(f"Missing packaging file: {required}")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
print(f"NoteSys v{version} source audit passed (168 SVGs, bundled fonts, cleanup, workspace & single-source versioning).")
