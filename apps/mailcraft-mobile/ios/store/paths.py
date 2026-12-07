"""Locate signed resources from the extension executable after each package update."""
import re
import sys
from pathlib import Path

header = Path(sys.argv[1])
data = header.read_text()
for key, path in {
    "PGBINDIR": "/MailCraft/Extensions/MailCraftAgentStore.appex",
    "PGSHAREDIR": "/MailCraft/Extensions/MailCraftAgentStore.appex/Runtime/share/postgresql",
    "PKGLIBDIR": "/MailCraft/Frameworks",
}.items():
    data, matches = re.subn(r'^#define '+key+r' ".*?"$', '#define '+key+' "'+path+'"', data, flags=re.M)
    if matches != 1:
        raise SystemExit(f"Expected one definition for {key}")
header.write_text(data)
