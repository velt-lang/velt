"""Runs printed WGSL on a Vulkan device as a library would: from the description only.

A job is JSON: text, symbol, params [[name, symbol, kind, w for written or i for the index, type]],
data {param: list or number}, count, steps, rotate? Buffers' bytes go in and come out as u32 bits."""
import json, sys
import numpy as np, wgpu

DT = {"f32": np.float32, "i32": np.int32, "u32": np.uint32}

def module(job):
    out, call, fields, use, k = [job["text"]], [], [], [], 0
    for name, sym, kind, written, ty in job["params"]:
        if kind == "buffer":
            mode = "read_write" if written else "read"
            out.append(f"@group(0) @binding({k}) var<storage, {mode}> {sym}: array<{ty}>;"); k += 1
            # An array the function doesn't read has no place in an automatic layout.
            use.append(f"_ = &{sym}; ")
        elif written == "i":
            call.append("gpu_id.x")
        else:
            fields.append((name, sym, ty))
            call.append(f"gpu_block.{sym} != 0u" if ty == "bool" else f"gpu_block.{sym}")
    if fields:
        out.append("struct gpu_Block { " + ", ".join(f"{s}: {'u32' if t == 'bool' else t}" for _, s, t in fields) + " }")
        out.append(f"@group(0) @binding({k}) var<uniform> gpu_block: gpu_Block;")
    out.append("@compute @workgroup_size(64)\nfn gpu_main(@builtin(global_invocation_id) gpu_id: vec3<u32>) {\n"
               f"  {''.join(use)}\n  if (gpu_id.x < {job['count']}u) {{ {job['symbol']}({', '.join(call)}); }}\n}}")
    return "\n".join(out), fields

def run(job, device):
    text, fields = module(job)
    pipe = device.create_compute_pipeline(layout="auto", compute={"module": device.create_shader_module(code=text), "entry_point": "gpu_main"})
    U = wgpu.BufferUsage
    bufs = {}
    for name, _, kind, _, ty in job["params"]:
        if kind == "buffer":
            bits = np.array(job["data"][name], dtype=np.uint32)
            bufs[name] = device.create_buffer_with_data(data=bits, usage=U.STORAGE | U.COPY_SRC)
    order = [p[0] for p in job["params"] if p[2] == "buffer"]
    for step in range(job.get("steps", 1)):
        words = b""
        for name, _, ty in fields:
            v = step if name == job.get("step") else job["data"][name]
            words += np.array([v], dtype=DT.get(ty, np.uint32)).tobytes()
        binds = list(order)
        for _ in range(step % 3 if "rotate" in job else 0):  # [last, now, next] = [now, next, last]
            m = dict(zip(job["rotate"], job["rotate"][1:] + job["rotate"][:1]))
            binds = [m.get(b, b) for b in binds]
        entries = [{"binding": k, "resource": {"buffer": bufs[b], "offset": 0, "size": bufs[b].size}} for k, b in enumerate(binds)]
        if fields:
            u = device.create_buffer_with_data(data=words.ljust(16, b"\0"), usage=U.UNIFORM)
            entries.append({"binding": len(binds), "resource": {"buffer": u, "offset": 0, "size": u.size}})
        group = device.create_bind_group(layout=pipe.get_bind_group_layout(0), entries=entries)
        enc = device.create_command_encoder(); p = enc.begin_compute_pass()
        p.set_pipeline(pipe); p.set_bind_group(0, group); p.dispatch_workgroups((job["count"] + 63) // 64); p.end()
        device.queue.submit([enc.finish()])
    return {b: np.frombuffer(device.queue.read_buffer(bufs[b]), dtype=np.uint32) for b in order}

def device():
    return wgpu.gpu.request_adapter_sync(power_preference="high-performance").request_device_sync()

def apart(a, b, relative):
    """How far apart; where `relative` is given, 0.001 stands for that part of the number."""
    a, b = a.view(np.float32).astype(np.float64), b.view(np.float32).astype(np.float64)
    d = np.where(np.isnan(a) & np.isnan(b), 0, np.abs(a - b))
    return d if relative is None else d / np.maximum(1, np.abs(b)) * (0.001 / relative)

if __name__ == "__main__":
    lines = open(sys.argv[1]).read().splitlines(); dev = device()
    bad = 0
    for line in lines:
        if not line.startswith("{"): continue
        job = json.loads(line); got = run(job, dev)
        for name, _, kind, written, ty in job["params"]:
            if kind != "buffer": continue
            want = np.array(job["after"][name], dtype=np.uint32); g = got[name]
            if ty == "f32":
                d = apart(g, want, job.get("relative")); off = int((d > job.get("tol", 1e-3)).sum()); allow = int(len(want) * job.get("loose", 0))
                ok = off <= allow; note = f"most {d.max():.2g}, {off} of {len(want)} off by more than {job.get('tol', 1e-3)}"
            else:
                off = int((g != want).sum()); allow = int(len(want) * job.get("loose", 0)) if job.get("loose_ints") else 0
                ok = off <= allow; note = f"{off} of {len(want)} differ"
                if not ok:
                    i = int(np.nonzero(g != want)[0][0]); note += f"; first at {i}: card {g[i]:#x}, processor {want[i]:#x}"
            bad += not ok
            if not ok or "-v" in sys.argv: print("ok " if ok else "BAD", job["title"], name, note)
    print("jobs", sum(l.startswith("{") for l in lines), "bad", bad); sys.exit(bad > 0)
