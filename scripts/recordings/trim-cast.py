"""Drops the off-camera setup from a cast: everything before the first screen clear."""
import json
import sys

path = sys.argv[1]
with open(path) as f:
    header, *events = [json.loads(line) for line in f if line.strip()]
start = next(i for i, e in enumerate(events) if "\x1b[2J" in e[2])
t0 = events[start][0]
with open(path, "w") as f:
    f.write(json.dumps(header) + "\n")
    for t, kind, data in events[start:]:
        f.write(json.dumps([round(t - t0, 6), kind, data]) + "\n")
