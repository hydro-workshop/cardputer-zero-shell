"""A/B Home on the same Pi, PTY and RGB565 RAM damage paths."""
import argparse
import json
from pathlib import Path
import statistics
import struct
import tempfile
import time

from verify import HERE, Pty, memory_argv


def stats(pid):
    root = Path("/proc") / str(pid)
    status = (root / "status").read_text()
    memory = (root / "smaps_rollup").read_text()
    cpu, _, quanta = map(int, (root / "schedstat").read_text().split())
    field = lambda text, key: int(next(line for line in text.splitlines()
                                      if line.startswith(key + ":")).split()[1])
    return dict(rss_kib=field(memory, "Rss"), pss_kib=field(memory, "Pss"),
                voluntary=field(status, "voluntary_ctxt_switches"),
                involuntary=field(status, "nonvoluntary_ctxt_switches"),
                cpu_ns=cpu, quanta=quanta)


def event(pty, pixels, startup=False, screen='home'):
    if pixels:
        data = pty.receive()
        assert len(data) == 8, data
        count, = struct.unpack("<Q", data)
        if startup:
            assert count == 108_800, count
        return time.monotonic_ns(), count
    # First present is complete once the footer reaches the master PTY.
    data = pty.until(b"Lock" if screen == "home" else b"Esc") if startup else pty.receive()
    observed = time.monotonic_ns()
    return observed, len(data)


def experiment(argv, work, pixels, idle, inputs, screen):
    # Keep Home's live clock in the same minute during this short run. A minute
    # change legitimately adds the clock rectangle to a keyboard update.
    if screen == "home":
        budget = idle + 3 + inputs * 0.02
        remaining = 60 - time.time() % 60
        if budget < 60 and remaining < budget:
            time.sleep(remaining + 0.1)
    with Pty(argv, work, pixels=pixels) as pty:
        ready, _ = event(pty, pixels, startup=True, screen=screen)
        pty.drain()
        result = dict(start_ms=(ready - pty.start) / 1e6)
        time.sleep(0.2)
        before = stats(pty.process.pid)
        time.sleep(idle)
        after = stats(pty.process.pid)
        pty.drain()
        active_before = stats(pty.process.pid)
        latencies, payloads = [], []
        for i in range(inputs):
            sent = time.monotonic_ns()
            keys = (b"x", b"\x1b[A") if screen == "home" else (b"\r", b"z")
            pty.send(keys[i % 2])
            shown, payload = event(pty, pixels)
            latencies.append((shown - sent) / 1e6)
            if pixels:
                if screen == "home":
                    assert payload >= 24_320, payload
                payloads.append(payload)
            else:
                assert payload, payload
                pty.drain(0.001)
            time.sleep(0.008)
        active_after = stats(pty.process.pid)
        result.update(
            rss_kib=before["rss_kib"], pss_kib=before["pss_kib"],
            idle_cpu_ms=(after["cpu_ns"] - before["cpu_ns"]) / 1e6,
            idle_voluntary=after["voluntary"] - before["voluntary"],
            idle_involuntary=after["involuntary"] - before["involuntary"],
            idle_quanta=after["quanta"] - before["quanta"],
            input_cpu_ms=(active_after["cpu_ns"] - active_before["cpu_ns"]) / 1e6,
            latency_ms=latencies,
            dirty_bytes=payloads[0] if payloads else None,
            damage=payloads,
        )
        return result


def summarize(samples):
    result = {}
    for key in samples[0]:
        values = [sample[key] for sample in samples if key in sample and sample[key] is not None]
        if key == "latency_ms":
            inputs = sorted(x for values_for_run in values for x in values_for_run)
            result["present_p50_ms"] = round(statistics.median(inputs), 3)
            result["present_p95_ms"] = round(inputs[int(0.95 * (len(inputs) - 1))], 3)
        elif key != "damage" and values:
            result[key] = round(statistics.median(values), 3)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("baseline", type=Path)
    parser.add_argument("prototype", type=Path)
    parser.add_argument("--screen", choices=("home", "files"), default="home")
    parser.add_argument("--idle", type=float, default=15.3)
    parser.add_argument("--inputs", type=int, default=40)
    parser.add_argument("--repeats", type=int, default=3)
    options = parser.parse_args()
    if options.idle < 5 or options.inputs < 2 or options.repeats < 2:
        parser.error("use >=5 idle seconds, >=2 inputs and >=2 repetitions")
    entries = [options.baseline.resolve(), options.prototype.resolve()]
    results = {}
    with tempfile.TemporaryDirectory(dir=HERE) as temp:
        work = Path(temp)
        config = work / "benchmark.ini"
        config.write_text(f"[display]\ntimeout_seconds = 0\n[status]\nrefresh_seconds = 5\n"
                          f"[navigation]\nstart_screen={options.screen}\n")
        if options.screen == "files":
            (work / "aaa-readme.txt").write_text("Example preview\n" * 20)
        for pixels in (False, True):
            samples = [[], []]
            for run in range(options.repeats):
                for i in (range(2) if run % 2 == 0 else reversed(range(2))):
                    args = ["--config", str(config)]
                    argv = (memory_argv(entries[i], i == 1, args) if pixels else
                            [str(entries[i]), *args, "--renderer", "ansi"])
                    samples[i].append(experiment(argv, work, pixels, options.idle, options.inputs, options.screen))
            if pixels and options.screen == "files":
                expected = samples[0][0]["damage"]
                assert all(run["damage"] == expected for runs in samples for run in runs), samples
            results["rgb565_ram" if pixels else "ansi_pty"] = dict(
                zip(("python", "rust"), map(summarize, samples)))
    print(json.dumps(results, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
