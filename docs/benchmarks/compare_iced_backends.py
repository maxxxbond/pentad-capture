#!/usr/bin/env python3
"""Compare explicit tiny-skia/wgpu renderers, not desktop presentation latency.

Uses the same GPU+proof test executable for both contenders, exact synthetic
input SHA, real production widget tree, and full offscreen RGBA readback.
Linux host, Python stdlib only. Never silently substitutes a software renderer
for a requested wgpu instance. A CPU/virtual adapter remains classified as such.
"""
import argparse
import hashlib
import json
import os
import pathlib
import platform
import re
import statistics
import subprocess
import tempfile
import threading
import time


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def execute(command, env, timeout):
    start = time.perf_counter_ns()
    process = subprocess.Popen(command, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True, bufsize=1)
    lines = []
    ready = []

    def collect():
        for line in process.stdout:
            if "PENTAD_READY" in line and not ready:
                ready.append((time.perf_counter_ns() - start) / 1e6)
            lines.append(line)

    thread = threading.Thread(target=collect, daemon=True)
    thread.start()
    try:
        result = process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        thread.join()
        raise RuntimeError(f"process timeout after {timeout}s: {''.join(lines)}")
    thread.join()
    output = "".join(lines)
    if result:
        raise RuntimeError(f"process failed ({result}): {output}")
    return output, ready[0] if ready else None


def run_test(bin_path, cpus, name, env, timeout):
    return execute(["taskset", "--cpu-list", cpus, str(bin_path), "--ignored",
                    "--exact", f"ui::proof::{name}", "--nocapture", "--test-threads=1"], env, timeout)


def parse_trace(text, ready):
    metric = re.search(r"^backend4k (.*)$", text, re.M)
    if not metric or ready is None:
        raise RuntimeError(f"missing measured output: {text}")
    fields = dict(re.findall(r"(\w+)=([^ ]+)", metric.group(1)))
    raw = {}
    for key in ("dispatch_ms", "move_to_rgba_ms"):
        line = re.search(rf"^raw_{key} (\[.*\])$", text, re.M)
        if not line:
            raise RuntimeError(f"missing raw {key}: {text}")
        values = json.loads(line.group(1))
        if len(values) != 30 or any(x < 0 for x in values):
            raise RuntimeError(f"invalid raw {key}")
        raw[key] = values
    peak = re.fullmatch(r"Some\((\d+)\)", fields["process_peak_kib"])
    if not peak:
        raise RuntimeError("peak RSS unavailable")
    if fields["mode"] != "release":
        raise RuntimeError("use a release proof executable")
    return {
        "backend": fields["backend"], "layers": int(fields["layers"]),
        "scale": float(fields["scale"]), "process_to_first_rgba_ms": ready,
        "first_rgba_ms": float(fields["first_rgba_ms"]),
        "peak_rss_kib": int(peak.group(1)), "sample_checksum": int(fields["sample_checksum"]),
        "dispatch_p50_ms": statistics.median(raw["dispatch_ms"]),
        "dispatch_p95_ms": sorted(raw["dispatch_ms"])[28],
        "move_to_rgba_p50_ms": statistics.median(raw["move_to_rgba_ms"]),
        "move_to_rgba_p95_ms": sorted(raw["move_to_rgba_ms"])[28], **raw,
    }


def summarize(data):
    result = {}
    for scale, layers, backend in sorted({(x["scale"], x["layers"], x["backend"]) for x in data}):
        items = [x for x in data if (x["scale"], x["layers"], x["backend"]) == (scale,layers,backend)]
        result[f"{scale:g}x/{layers}/{backend}"] = {
            "process_runs": len(items), **{key: statistics.median(x[key] for x in items) for key in
            ("first_rgba_ms", "process_to_first_rgba_ms", "peak_rss_kib", "dispatch_p50_ms",
             "dispatch_p95_ms", "move_to_rgba_p50_ms", "move_to_rgba_p95_ms")}}
    return result


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--test-bin", required=True, type=pathlib.Path)
    ap.add_argument("--input", required=True, type=pathlib.Path)
    ap.add_argument("--output", required=True, type=pathlib.Path)
    ap.add_argument("--cpus", required=True, help="same taskset CPU list for each backend")
    ap.add_argument("--wgpu-backend", choices=["gl", "vulkan"], required=True)
    ap.add_argument("--software", action="store_true", help="force Mesa software EGL, label results as software")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--scales", nargs="+", type=float, choices=[1.,1.25,1.5,2.], default=[1.,1.25,1.5,2.])
    ap.add_argument("--layers", nargs="+", type=int, choices=[0,11], default=[0,11])
    ap.add_argument("--timeout", type=int, default=180)
    args = ap.parse_args()
    if args.runs < 1:
        ap.error("runs must be positive")
    bin_path, scene = args.test_bin.resolve(strict=True), args.input.resolve(strict=True)
    if args.software and args.wgpu_backend != "gl":
        ap.error("--software specifically selects Mesa surfaceless EGL/GL")
    env = os.environ.copy()
    env["WGPU_BACKEND"] = args.wgpu_backend
    env["PENTAD_CAPTURE_BENCH_SCENE"] = str(scene)
    with tempfile.TemporaryDirectory(prefix="capture-render-bench-") as runtime:
        if args.software:
            env.update(LIBGL_ALWAYS_SOFTWARE="1", EGL_PLATFORM="surfaceless",
                       MESA_SHADER_CACHE_DIR=runtime, XDG_RUNTIME_DIR=runtime)
        adapter_output, _ = run_test(bin_path, args.cpus, "probe_wgpu_adapter", env, args.timeout)
        adapter = re.search(r"^selected_adapter (.*)$", adapter_output, re.M)
        if not adapter:
            raise RuntimeError(f"no selected adapter identity: {adapter_output}")
        identity = adapter.group(1)
        cpu = "device_type: Cpu" in identity or any(s in identity.lower() for s in ("llvmpipe", "softpipe", "swiftshader", "software rasterizer"))
        virtual = "device_type: VirtualGpu" in identity
        device_type = ("software" if cpu else "virtual" if virtual else
                       "hardware-reported" if any(x in identity for x in
                                                  ("device_type: IntegratedGpu", "device_type: DiscreteGpu"))
                       else "unverified")
        if args.software and not cpu:
            raise RuntimeError("software was requested but probe didn't identify CPU adapter")
        result = {
            "mode":"headless_no_compositor_full_rgba_readback", "source":[3840,2160],
            "viewport":[1080,740], "moves":30, "source_sha256":sha(scene),
            "executable_sha256":sha(bin_path), "platform":platform.platform(),
            "cpus": args.cpus, "processor_model": next((x.split(":",1)[1].strip() for x in pathlib.Path("/proc/cpuinfo").read_text().splitlines() if x.startswith("model name")), None),
            "adapter_probe": adapter_output, "wgpu_adapter_class":device_type,
            "wgpu_backend":args.wgpu_backend, "software_forced":args.software,
            "page_cache":"normal", "shader_cache":"fresh temporary cache shared by all runs" if args.software else "platform default",
            "raw": [], "summary":{}, "planned_process_runs":args.runs*len(args.scales)*len(args.layers)*2,
            "complete":False,
        }
        args.output.parent.mkdir(exist_ok=True, parents=True)
        def save():
            result["summary"] = summarize(result["raw"])
            temporary = args.output.with_name(args.output.name + ".tmp")
            temporary.write_text(json.dumps(result, indent=2)+"\n")
            temporary.replace(args.output)
        save()
        print(f"adapter={identity}\nclass={device_type}", flush=True)
        for repetition in range(args.runs):
            for scale in args.scales:
                for layers in args.layers:
                    backends = ["tiny-skia", "wgpu"] if repetition % 2 == 0 else ["wgpu","tiny-skia"]
                    for backend in backends:
                        case_env = env | {"PENTAD_CAPTURE_BENCH_BACKEND":backend,
                                         "PENTAD_CAPTURE_BENCH_LAYERS":str(layers),
                                         "PENTAD_CAPTURE_BENCH_SCALE":str(scale)}
                        text, ready = run_test(bin_path, args.cpus, "headless_backend_trace", case_env, args.timeout)
                        row=parse_trace(text, ready)
                        if (row["backend"],row["layers"],row["scale"]) != (backend,layers,scale):
                            raise RuntimeError("trace does not match requested case")
                        result["raw"].append(row | {"repetition":repetition})
                        save()
                        print(f"{repetition+1}/{args.runs} {scale:g}x {layers} layers {backend}: {row['move_to_rgba_p50_ms']:.3f} ms", flush=True)
        result["complete"]=True
        save()


if __name__ == "__main__":
    main()
