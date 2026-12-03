# SPDX-License-Identifier: LGPL-3.0-or-later
"""Compile original shader stages, matching build.gradle flags and variant names."""
import hashlib, json, pathlib, re, shutil, subprocess, sys
repo=pathlib.Path(__file__).resolve().parents[1]
out=pathlib.Path(sys.argv[1]).resolve()
out.mkdir(parents=True,exist_ok=True)
manifest={}
pattern=re.compile(r"\.(rgen|rchit|rahit|rmiss|rcall|comp|vert|frag)(\.slang)?$")
def compile_one(src,name,extra):
    dst=out/(name+".spv")
    assert dst.name not in manifest, dst.name
    if src.suffix==".slang":
        cmd=["slangc",str(src),"-target","spirv","-profile","spirv_1_5","-matrix-layout-column-major","-warnings-as-errors","all","-warnings-disable","41012","-g"]
    else:
        cmd=["glslangValidator","-V","--target-env","vulkan1.2","-g"]
    cmd+=extra+([] if src.suffix==".slang" else [str(src)])+["-o",str(dst)]
    subprocess.run(cmd,check=True)
    subprocess.run(["spirv-val","--target-env","vulkan1.2",str(dst)],check=True)
    manifest[dst.name]={"source":src.relative_to(repo).as_posix(),"source_sha256":hashlib.sha256(src.read_bytes()).hexdigest(),"spv_sha256":hashlib.sha256(dst.read_bytes()).hexdigest(),"defines":extra}
for p in sorted((repo/"shaders").rglob("*")):
    if not p.is_file() or not pattern.search(p.name):continue
    base=p.name.removesuffix(".slang")
    compile_one(p,base,[])
    if base=="world.rgen":compile_one(p,"world_ser.rgen",["-DCAUSTICA_ENABLE_EXT_SER","-capability","spvShaderInvocationReorderEXT"])
    if base=="fg_sky_mask.comp":compile_one(p,"fg_sky_mask_rgba8.comp",["-DCAUSTICA_FG_MASK_RGBA8"])
    if base=="native_fg_interp.comp":compile_one(p,"native_fg_interp_rgba8.comp",["-DCAUSTICA_NFG_RGBA8"])
    if base in ("world.rchit", "world.rahit"):
        compile_one(p,"horizon_"+base,["-DCAUSTICA_HORIZON"])
assert all(k in manifest for k in ("world.rgen.spv","world_primary.rgen.spv","world.rchit.spv","world.rahit.spv","world.rmiss.spv","world_ser.rgen.spv","svgf_reproject.comp.spv","svgf_atrous.comp.spv","display.comp.spv"))
(out/"manifest.json").write_text(json.dumps({"stages":manifest,"source_tree":{p.relative_to(repo).as_posix():hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted((repo/"shaders").rglob("*")) if p.is_file()}},indent=2)+"\n")
