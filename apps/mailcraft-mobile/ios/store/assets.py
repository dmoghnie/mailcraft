"""Install a blank cluster and resolve modules from signed frameworks."""
import sys
import zipfile
from pathlib import Path

archives, output = map(Path, sys.argv[1:])
for name, folder in (("cluster", "BlankCluster"), ("runtime", "Runtime")):
    with zipfile.ZipFile(archives / (name + ".zip")) as archive:
        archive.extractall(output / folder)
control = output / "Runtime/share/postgresql/extension/vector.control"
control.write_text(control.read_text().replace("$libdir/vector", "$libdir/MCVector.framework/MCVector"))
