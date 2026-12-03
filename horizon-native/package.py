# SPDX-License-Identifier: LGPL-3.0-or-later
"""Build and structurally check Horizon's documented native source archive."""
import json, pathlib, re, sys, tomllib, zipfile
root=pathlib.Path(__file__).resolve().parent
meta=json.loads((root/"horizon-native.json").read_text())
bundle=root/"mixins"/meta["id"]
m=tomllib.loads((bundle/"horizon-mixin.toml").read_text())
assert meta["schema"]==1 and meta["game"]=="26.3"
assert re.fullmatch(r"[a-z0-9_]{1,64}",meta["id"])
assert m["mod"]["id"]==meta["id"] and m["mod"]["version"]==meta["version"]
assert m["compatibility"]["horizon_revision"]==meta["horizon"]
for key in ("horizon","mixins"): assert re.fullmatch(r"[0-9a-f]{40}",meta[key])
for entry in m.get("injection",[]): assert (bundle/entry["helper"]).is_file()
for entry in m.get("module",[]): assert (bundle/entry["source"]).is_file()
out=pathlib.Path(sys.argv[1]);out.parent.mkdir(parents=True,exist_ok=True)
files=sorted(p for p in bundle.rglob("*") if p.is_file())
assert all(not p.is_symlink() and (p.suffix in (".rs",".toml") or p.name.startswith(("README","LICENSE","COPYING"))) for p in files)
assert len(files)<=512 and sum(p.stat().st_size for p in files)<=64*1024*1024
with zipfile.ZipFile(out,"w",zipfile.ZIP_DEFLATED) as z:
    z.write(root/"horizon-native.json","horizon-native.json")
    for p in files: z.write(p,p.relative_to(root).as_posix())
    for name in ("LICENSE.md","COPYING","COPYING.LESSER"):
        z.write(root.parent/name,f'mixins/{meta["id"]}/{name}')
with zipfile.ZipFile(out) as z: assert z.testzip() is None
print(out)
