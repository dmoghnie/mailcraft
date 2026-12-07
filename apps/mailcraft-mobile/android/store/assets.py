"""Package a blank PostgreSQL 17 cluster and the exact resources used by the agent helper."""
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

def pack(directory, destination):
    with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(directory.rglob("*")):
            archive.write(path, path.relative_to(directory))

def main():
    pg, vector, destination = map(Path, sys.argv[1:4])
    destination.mkdir(exist_ok=True, parents=True)
    initdb = os.environ.get("PG17_INITDB", "initdb")
    version = subprocess.check_output([initdb, "--version"], text=True)
    if not any(word.startswith("17.") for word in version.split()):
        raise SystemExit("PG17_INITDB must name a PostgreSQL 17 initdb")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR")) as scratch:
        work = Path(scratch)
        cluster = work / "cluster"
        subprocess.run([initdb, "-D", cluster, "-U", "postgres", "--no-sync", "--encoding=UTF8", "--locale=C", "--locale-provider=libc", "--auth=trust"],
                       env={**os.environ, "TZ": "UTC", "LC_ALL": "C"}, check=True)
        # API 26 has no POSIX shm_open. The mapped-file implementation is included in PostgreSQL.
        with (cluster / "postgresql.conf").open("a") as config:
            config.write("\ndynamic_shared_memory_type = mmap\nshared_memory_type = mmap\ntimezone = 'UTC'\nlog_timezone = 'UTC'\n")
        runtime = work / "runtime"
        share = runtime / "share/postgresql"
        extension = share / "extension"
        extension.mkdir(parents=True)
        (extension / "vector.control").write_bytes((vector / "vector.control").read_bytes())
        (extension / "vector--0.8.1.sql").write_bytes((vector / "sql/vector.sql").read_bytes())
        zones = share / "timezonesets"
        zones.mkdir()
        (zones / "Default").write_bytes((pg / "src/timezone/tznames/Default").read_bytes())
        subprocess.run(["zic", "-d", share / "timezone", "-"], input="Zone UTC 0 - UTC\n", text=True, check=True)
        (runtime / ".extracted").touch()
        pack(cluster, destination / "cluster.zip")
        pack(runtime, destination / "runtime.zip")

if __name__ == "__main__":
    main()
