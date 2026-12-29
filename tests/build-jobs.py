import runpy
from pathlib import Path
from tempfile import TemporaryDirectory

helper = runpy.run_path(str(Path(__file__).resolve().parents[1] / "bin/ps5-wc-build-jobs"))
jobs, capacity, mib = (helper[key] for key in ("jobs", "capacity", "MIB"))
assert jobs(1, 32000 * mib) == 1
assert jobs(16, 2048 * mib) == 1
assert jobs(4, 32000 * mib) == 3
assert jobs(32, 64000 * mib) == 8
with TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / "self").mkdir()
    (root / "self/cgroup").write_text("0::/slice/session\n")
    (root / "meminfo").write_text("MemAvailable: 16777216 kB\n")
    assert capacity(16, root, root) == (16, 16384 * mib)
    (root / "slice/session").mkdir(parents=True)
    (root / "slice/session/memory.max").write_text("max")
    (root / "slice/memory.max").write_text(str(4096 * mib))
    (root / "slice/memory.current").write_text(str(2048 * mib))
    assert jobs(*capacity(16, root, root)) == 1
    (root / "slice/memory.max").write_text("max")
    (root / "slice/cpu.max").write_text("200000 100000")
    child = root / "slice/session/cpu.max"
    child.write_text("max 100000")
    assert jobs(*capacity(16, root, root)) == 1
    child.write_text("800000 100000")
    assert capacity(16, root, root)[0] == 2
    (root / "slice/cpu.max").write_text("max 100000")
    assert jobs(*capacity(4, root, root)) == 3
    child.write_text("250000 100000")
    assert jobs(*capacity(16, root, root)) == 2
    child.write_text("50000 100000")
    assert jobs(*capacity(16, root, root)) == 1
    child.write_text("200000 0")
    assert jobs(*capacity(16, root, root)) == 8
    (root / "self/cgroup").write_text("0::/\n")
    (root / "cpu.max").write_text("400000 100000")
    assert jobs(*capacity(16, root, root)) == 3
print("Build parallelism tests passed.")
