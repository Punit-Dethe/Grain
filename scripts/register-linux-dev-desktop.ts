import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

if (process.platform !== "linux") {
  throw new Error("The Grain development desktop entry is for Linux.");
}

const checkout = resolve(import.meta.dir, "..");
const dataHome = process.env.XDG_DATA_HOME || join(homedir(), ".local/share");
const directory = join(dataHome, "applications");
const entry = join(directory, "com.grain.app.desktop");

// Desktop-entry values are unescaped before the Exec command is parsed.
const value = (text: string) =>
  text.replaceAll("\\", "\\\\").replaceAll("\n", "\\n").replaceAll("\r", "\\r");
const bun = process.execPath.replace(/["`$\\]/g, "\\$&").replaceAll("%", "%%");

mkdirSync(directory, { recursive: true });
try {
  writeFileSync(
    entry,
    `[Desktop Entry]
Type=Application
Name=Grain
Exec=${value(`"${bun}" run tauri dev`)}
Path=${value(checkout)}
Icon=${value(join(checkout, "src-tauri/icons/128x128@2x.png"))}
StartupWMClass=Grain
Terminal=false
NoDisplay=true
`,
    { flag: "wx" },
  );
  console.log(`Registered the Grain development icon at ${entry}`);
} catch (error) {
  if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
  console.log(`A Grain desktop entry already exists at ${entry}`);
}
