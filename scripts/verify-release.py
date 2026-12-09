#!/usr/bin/env python3
"""Verify the exact ZIP that will be shipped. No network service is contacted by Pulse except loopback."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import tarfile
import tempfile
import time
import urllib.request
import zipfile

LLAMA = "https://github.com/ggml-org/llama.cpp/releases/download/b13075/"
RUNTIMES = {
    "windows": ("llama-b13075-bin-win-cpu-x64.zip", "f4f91398056d28d5259419f683599221972bb3ca5dc062109cccb3e6b003d93b"),
    "linux": ("llama-b13075-bin-ubuntu-x64.tar.gz", "81aaad80f1b35cf663582b840f83307741b55333028e559b76eea22f30657a71"),
}
MODEL_URL = ("https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/resolve/"
             "09816acd5d99df7be770d85ea30822623dab342c/SmolLM2-135M-Instruct-Q4_K_M.gguf")
MODEL_HASH = "2e8040ceae7815abe0dcb3540b9995eaa1fa0d2ca9e797d0a635ae4433c68c2d"
OLD_URL = ("https://github.com/ajmedinaf/Pulse/releases/download/v1.2.1-rc.1/"
           "Pulse-1.2.1-rc.1-compute-evidence.zip")
OLD_HASH = "883926ea3dc44f6053bf32f16fd48d7eabf6aa87c655b88c63044d90fb9dc2c1"


def check_hash(path, expected):
    with path.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != expected:
        raise RuntimeError(f"SHA-256 mismatch for {path.name}: {actual}")


def download(url, path, digest):
    subprocess.run(["curl", "--fail", "--location", "--silent", "--show-error", "--retry", "4",
                    "--max-time", "180", "--output", str(path), url], check=True)
    check_hash(path, digest)
    return path


def verify(args, work):
    name = "pulse.exe" if os.name == "nt" else "pulse"
    if args.checksum.name != args.archive.name + ".sha256":
        raise RuntimeError("checksum does not match archive name")
    expected = args.checksum.read_text(encoding="ascii").strip()
    check_hash(args.archive, expected)
    with zipfile.ZipFile(args.archive) as package:
        if set(package.namelist()) != {name, "LICENSE", "THIRD-PARTY-NOTICES.txt", "CHANGELOG.md", "README.md"}:
            raise RuntimeError("unexpected files in distributable ZIP")
        package.extractall(work)
    pulse = work / name
    pulse.chmod(0o755)
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}

    def run(*cmd, expect=0, marker=None):
        p = subprocess.run([str(pulse), *map(str, cmd)], cwd=work, env=env, text=True,
                           encoding="utf-8", errors="replace", timeout=90, capture_output=True)
        print(f"pulse {cmd[0]} -> {p.returncode}\n{p.stdout}{p.stderr}", flush=True)
        if p.returncode != expect or (marker is not None and marker not in p.stdout):
            raise RuntimeError(f"Unexpected result from pulse {cmd[0]}")
        return p.stdout

    if run("--version").strip() != f"pulse {args.version}":
        raise RuntimeError("wrong binary version")
    profiles = run("providers").strip().splitlines()
    if not profiles[0].startswith("PROVIDER\t") or len(profiles) < 22:
        raise RuntimeError("missing hosted provider profiles")
    run("simulate", "-n", "4", "-c", "2", "--output", "synthetic.json")
    run("demo", "-n", "4", "-c", "2", "--output", "alias.json")
    run("validate", "synthetic.json")
    if json.loads((work / "synthetic.json").read_text())["provenance"] != "synthetic_fixture":
        raise RuntimeError("simulation provenance was not marked")

    for name, code, marker in (("equivalent", 0, "PASS"), ("degraded", 3, "REGRESSION"),
                               ("incompatible", 4, "INCONCLUSIVE")):
        run("compare", args.evidence / "baseline.json", args.evidence / f"{name}.json",
            "--fail-on-regression", "--same-environment", "--relative-percent", "80",
            "--latency-tolerance-ms", "150", "--rate-tolerance", "2000",
            "--max-end-to-end-ms", "250", expect=code, marker=marker)

    with zipfile.ZipFile(download(OLD_URL, work / "old.zip", OLD_HASH)) as previous:
        (work / "old.json").write_bytes(previous.read("pair-1-cpu/short/c4/c4-r1.json"))
    run("validate", "old.json")
    run("report", "old.json", "--format", "html", "--output", "old.html")
    if "<html" not in (work / "old.html").read_text(encoding="utf-8").lower():
        raise RuntimeError("migration report is not HTML")

    target = "windows" if os.name == "nt" else "linux"
    asset, checksum = RUNTIMES[target]
    runtime = work / "runtime"
    archive = download(LLAMA + asset, work / asset, checksum)
    if target == "windows":
        with zipfile.ZipFile(archive) as z:
            z.extractall(runtime)
    else:
        with tarfile.open(archive) as t:
            t.extractall(runtime, filter="data")
    server = next(runtime.rglob("llama-server.exe" if target == "windows" else "llama-server"))
    model = download(MODEL_URL, work / "model.gguf", MODEL_HASH)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    root = f"http://127.0.0.1:{port}"
    with (work / "server.log").open("wb") as log:
        proc = subprocess.Popen([str(server), "-m", str(model), "--host", "127.0.0.1", "--port", str(port),
                                 "--alias", "pulse-smoke", "-t", "2", "-c", "1024", "-ngl", "0"],
                                cwd=server.parent, stdout=log, stderr=subprocess.STDOUT, env=env)
        try:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            deadline = time.monotonic() + 60
            while True:
                if proc.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("llama-server failed to become ready")
                try:
                    with opener.open(root + "/health", timeout=2) as response:
                        if response.status == 200:
                            break
                except OSError:
                    time.sleep(0.5)
            run("models", "--backend", "openai", "--endpoint", root + "/v1/models", marker="pulse-smoke")
            run("bench", "--backend", "openai", "--model", "pulse-smoke", "--endpoint",
                root + "/v1/chat/completions", "-n", "4", "-c", "1", "--warmup", "1",
                "--max-tokens", "12", "--include-usage", "false", "--prompt",
                "Complete the sentence in English: The capital of France is", "--output", "live.json")
            actual = json.loads((work / "live.json").read_text())
            if actual["provenance"] != "measured_endpoint" or actual["succeeded"] != 4:
                raise RuntimeError("The live run did not complete four measured requests")
            if not all(r.get("first_content_ms") is not None for r in actual["requests"]):
                raise RuntimeError("The live stream did not deliver content")
            run("validate", "live.json")
            run("report", "live.json", "--format", "html", "--output", "live.html")
            if "<html" not in (work / "live.html").read_text(encoding="utf-8").lower():
                raise RuntimeError("live report is not HTML")
        except Exception:
            print((work / "server.log").read_text(encoding="utf-8", errors="replace")[-12000:])
            raise
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--checksum", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=lambda s: Path(s).resolve())
    with tempfile.TemporaryDirectory(prefix="pulse-release-") as directory:
        verify(parser.parse_args(), Path(directory))
