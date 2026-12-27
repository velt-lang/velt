"""Bind the one-off planning and replay steps to their inputs."""
import hashlib
from pathlib import Path
from build import root


def stamp(files):
    h = hashlib.blake2b()
    for path in files:
        h.update(path.name.encode())
        h.update(path.stat().st_size.to_bytes(8, "little"))
        h.update(path.read_bytes())
    return h.hexdigest()


def compiler(install):
    home = root / install
    return stamp([home / "bin/veltc", *sorted((home / "std").rglob("*.velt"))])


def inputs(dest):
    obj = Path((dest / "object").read_text())
    paths = [dest / "aliases", obj, obj.with_name("index.json"), dest / "values.json"]
    for p in sorted(dest.glob("*/original")):
        path = Path(p.read_text())
        paths.extend([path, path.with_suffix(".args"), p.with_name("prepared.ll")])
    return stamp(paths)
