"""Write the licences to ship beside the plugin binaries."""

import json
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parent
data = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=root
))
packages = {p["name"]: p for p in data["packages"]}
notices = {}


def include(name, path):
    text = path.read_text(encoding="utf-8").strip()
    notices.setdefault(text, []).append(name)


include("AutoSynth (MIT OR Apache-2.0)", root.parent / "LICENSE-APACHE")
include("CLAP", root / "CLAP-MIT.txt")
include("VST 3 interfaces", root / "Steinberg-MIT.txt")
for name, package in sorted(packages.items()):
    label = name + " " + package["version"]
    if name == "autosynth-plugin":
        continue
    if name == "com-scrape-types":
        package = packages["vst3"]  # Both are in coupler-rs/vst3-rs.
    folder = Path(package["manifest_path"]).parent
    if package["license"] == "ISC":
        include(label, folder / "LICENSE")
        continue
    if "MIT" not in package["license"]:
        raise ValueError(f"Check the licence of {label}")
    files = ("LICENSE-MIT", "LICENSE.MIT", "LICENSE-MIT.md", "license-mit")
    include(label, next(folder / f for f in files if (folder / f).is_file()))
    if "Unicode-3.0" in package["license"]:
        include(label, folder / "LICENSE-UNICODE")

output = Path(data["target_directory"]) / "bundles" / "NOTICES.txt"
output.parent.mkdir(parents=True, exist_ok=True)
with output.open("w", encoding="utf-8") as out:
    for text, names in notices.items():
        print(", ".join(names), text, "", sep="\n\n", file=out)
