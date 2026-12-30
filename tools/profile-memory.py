#!/usr/bin/env python3
"""Launch a command and sample its Linux process memory without capturing the screen."""

import argparse
import csv
import datetime
import os
from pathlib import Path
import re
import subprocess
import sys
import time


PAGE_KIB = os.sysconf("SC_PAGE_SIZE") // 1024
CLK_TCK = os.sysconf(os.sysconf_names["SC_CLK_TCK"])
MAP_HEADER = re.compile(r"^[0-9a-f]+-[0-9a-f]+\s+\S+\s+\S+\s+\S+\s+\S+(?:\s+(.*))?$")
ROLLUP_FIELDS = (
    "Rss",
    "Pss",
    "Private_Clean",
    "Private_Dirty",
    "Shared_Clean",
    "Shared_Dirty",
    "Anonymous",
    "Swap",
)


def proc_stat(pid):
    try:
        text = Path(f"/proc/{pid}/stat").read_text()
        end = text.rfind(")")
        fields = text[end + 2 :].split()
        return {
            "state": fields[0],
            "ppid": int(fields[1]),
            "session": int(fields[3]),
            "utime": int(fields[11]),
            "stime": int(fields[12]),
            "threads": int(fields[17]),
            "vsz_kib": int(fields[20]) // 1024,
            "rss_kib": int(fields[21]) * PAGE_KIB,
            "comm": text[text.find("(") + 1 : end],
        }
    except (OSError, ValueError, IndexError):
        return None


def session_processes(session_id):
    processes = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        info = proc_stat(int(entry.name))
        if info and info["session"] == session_id and info["state"] != "Z":
            info["pid"] = int(entry.name)
            processes.append(info)
    return processes


def rollup(pid):
    values = {}
    try:
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            key, _, value = line.partition(":")
            if key in ROLLUP_FIELDS:
                values[key] = int(value.strip().split()[0])
    except (OSError, ValueError, IndexError):
        pass
    return values


def mapping_breakdown(pid):
    groups = {}
    current = None
    try:
        with open(f"/proc/{pid}/smaps", encoding="utf-8", errors="replace") as smaps:
            for line in smaps:
                match = MAP_HEADER.match(line)
                if match:
                    name = (match.group(1) or "").strip()
                    if not name:
                        name = "[anonymous]"
                    elif name.startswith("/"):
                        name = f"file:{name}"
                    current = groups.setdefault(
                        name,
                        {field: 0 for field in ROLLUP_FIELDS},
                    )
                    continue
                if current is None:
                    continue
                key, _, value = line.partition(":")
                if key in ROLLUP_FIELDS:
                    try:
                        current[key] += int(value.strip().split()[0])
                    except (ValueError, IndexError):
                        pass
    except OSError:
        return {}
    return groups


def timestamp():
    return datetime.datetime.now().astimezone().isoformat(timespec="milliseconds")


def main():
    parser = argparse.ArgumentParser(
        description="Launch a game and record Linux RSS/PSS and memory mappings; no screenshots."
    )
    parser.add_argument("--output", type=Path, help="output directory (default: a new directory in /tmp)")
    parser.add_argument("--interval", type=float, default=1.0, help="process sample interval in seconds")
    parser.add_argument(
        "--maps-interval",
        type=float,
        default=10.0,
        help="full mapping breakdown interval in seconds",
    )
    parser.add_argument("command", nargs=argparse.REMAINDER, help="command to launch after --")
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("provide a command after --, for example: target/release/livenyan /path/game.exe")
    if not sys.platform.startswith("linux") or not Path("/proc/self/smaps_rollup").exists():
        parser.error("this profiler requires Linux /proc smaps_rollup")
    if args.interval <= 0 or args.maps_interval <= 0:
        parser.error("--interval and --maps-interval must be positive")

    output = args.output or Path("/tmp") / (
        "livenyan-memory-" + datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    )
    output.mkdir(parents=True, exist_ok=False)
    log_path = output / "run.log"
    process_path = output / "processes.tsv"
    mapping_path = output / "mappings.tsv"
    env = os.environ.copy()
    env.setdefault("LIVENYAN_LOG", "info")

    with log_path.open("wb") as log_file, process_path.open(
        "w", newline="", encoding="utf-8"
    ) as process_file, mapping_path.open("w", newline="", encoding="utf-8") as mapping_file:
        process_writer = csv.writer(process_file, delimiter="\t")
        mapping_writer = csv.writer(mapping_file, delimiter="\t")
        process_writer.writerow(
            [
                "timestamp",
                "pid",
                "ppid",
                "comm",
                "cpu_pct_one_core",
                "threads",
                "rss_kib",
                "vsz_kib",
                "pss_kib",
                "private_clean_kib",
                "private_dirty_kib",
                "shared_clean_kib",
                "shared_dirty_kib",
                "anonymous_kib",
                "swap_kib",
                "mem_available_kib",
            ]
        )
        mapping_writer.writerow(
            [
                "timestamp",
                "pid",
                "comm",
                "mapping",
                "rss_kib",
                "pss_kib",
                "private_clean_kib",
                "private_dirty_kib",
                "anonymous_kib",
                "swap_kib",
            ]
        )
        print(f"Output directory: {output}", flush=True)
        print(f"Running: {' '.join(command)}", flush=True)
        print("No screenshots are taken.", flush=True)
        process = subprocess.Popen(
            command,
            stdout=log_file,
            stderr=subprocess.STDOUT,
            env=env,
            start_new_session=True,
        )
        last_cpu = {}
        started = time.monotonic()
        last_maps = 0.0
        last_seen = started
        try:
            while True:
                now = time.monotonic()
                processes = session_processes(process.pid)
                if processes:
                    last_seen = now
                elif process.poll() is not None and now - last_seen >= 2.0:
                    break

                mem_available = ""
                try:
                    for line in Path("/proc/meminfo").read_text().splitlines():
                        if line.startswith("MemAvailable:"):
                            mem_available = int(line.split()[1])
                            break
                except (OSError, ValueError, IndexError):
                    pass
                stamp = timestamp()
                for info in processes:
                    pid = info["pid"]
                    previous = last_cpu.get(pid)
                    total_ticks = info["utime"] + info["stime"]
                    cpu = ""
                    if previous:
                        elapsed = max(now - previous[1], 0.001)
                        cpu = f"{max(0.0, (total_ticks - previous[0]) / CLK_TCK / elapsed * 100):.1f}"
                    last_cpu[pid] = (total_ticks, now)
                    values = rollup(pid)
                    process_writer.writerow(
                        [
                            stamp,
                            pid,
                            info["ppid"],
                            info["comm"],
                            cpu,
                            info["threads"],
                            values.get("Rss", info["rss_kib"]),
                            info["vsz_kib"],
                            values.get("Pss", ""),
                            values.get("Private_Clean", ""),
                            values.get("Private_Dirty", ""),
                            values.get("Shared_Clean", ""),
                            values.get("Shared_Dirty", ""),
                            values.get("Anonymous", ""),
                            values.get("Swap", ""),
                            mem_available,
                        ]
                    )
                process_file.flush()

                if now - last_maps >= args.maps_interval:
                    for info in processes:
                        for name, values in mapping_breakdown(info["pid"]).items():
                            mapping_writer.writerow(
                                [
                                    stamp,
                                    info["pid"],
                                    info["comm"],
                                    name,
                                    values["Rss"],
                                    values["Pss"],
                                    values["Private_Clean"],
                                    values["Private_Dirty"],
                                    values["Anonymous"],
                                    values["Swap"],
                                ]
                            )
                    mapping_file.flush()
                    last_maps = now

                time.sleep(args.interval)
        except KeyboardInterrupt:
            print("\nStopping launched process group...", flush=True)
            try:
                os.killpg(process.pid, 2)
            except ProcessLookupError:
                pass
            process.wait()
        return_code = process.wait()
    print(f"Exit code: {return_code}; logs and memory samples: {output}", flush=True)
    return return_code


if __name__ == "__main__":
    raise SystemExit(main())
