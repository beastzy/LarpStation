import runpy
from pathlib import Path
from tempfile import TemporaryDirectory

helper = runpy.run_path(str(Path(__file__).resolve().parents[1] / "bin/ps5-wc-build-jobs"))
jobs, headroom, mib = (helper[key] for key in ("jobs", "headroom", "MIB"))
assert jobs(1, 32000 * mib) == 1
assert jobs(16, 2048 * mib) == 1
assert jobs(4, 32000 * mib) == 3
assert jobs(32, 64000 * mib) == 8
with TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / "self").mkdir()
    (root / "self/cgroup").write_text("0::/slice/session\n")
    (root / "meminfo").write_text("MemAvailable: 16777216 kB\n")
    assert headroom(root, root) == 16384 * mib
    (root / "slice/session").mkdir(parents=True)
    (root / "slice/session/memory.max").write_text("max")
    (root / "slice/memory.max").write_text(str(4096 * mib))
    (root / "slice/memory.current").write_text(str(2048 * mib))
    assert jobs(16, headroom(root, root)) == 1
print("Build parallelism tests passed.")
