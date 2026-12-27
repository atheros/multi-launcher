import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

if (process.platform !== "darwin") process.exit(0);

const release = join(process.env.CARGO_TARGET_DIR || "target", "release");
const app = join(release, "Multi-Launcher.app");
const contents = join(app, "Contents");
mkdirSync(join(contents, "MacOS"), { recursive: true });
mkdirSync(join(contents, "Resources"), { recursive: true });
copyFileSync(join(release, "multi-launcher"), join(contents, "MacOS", "multi-launcher"));
copyFileSync("assets/Multi-Launcher.icns", join(contents, "Resources", "Multi-Launcher.icns"));
writeFileSync(join(contents, "Info.plist"), `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Multi-Launcher</string>
  <key>CFBundleIdentifier</key><string>local.multi-launcher</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>multi-launcher</string>
  <key>CFBundleIconFile</key><string>Multi-Launcher.icns</string>
</dict>
</plist>
`);
execFileSync("codesign", ["--force", "--sign", "-", app], { stdio: "inherit" });
