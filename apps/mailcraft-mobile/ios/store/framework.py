"""Describe the native module for signing and XCFramework assembly."""
from pathlib import Path
import plistlib
import sys

framework = Path(sys.argv[1])
name = framework.stem
platform = {"iphoneos": "iPhoneOS", "iphonesimulator": "iPhoneSimulator"}[sys.argv[2]]
data = dict(CFBundleExecutable=name, CFBundleIdentifier="io.github.zidan44.MailCraft."+name,
            CFBundleName=name, CFBundlePackageType="FMWK", CFBundleVersion="1",
            CFBundleShortVersionString="1", MinimumOSVersion="26.0", CFBundleSupportedPlatforms=[platform])
(framework / "Info.plist").write_bytes(plistlib.dumps(data))
