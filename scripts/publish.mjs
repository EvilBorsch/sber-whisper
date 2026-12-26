// Собирает текущую версию для ОС, на которой запущен, и выкладывает её в GitHub Releases:
//   npm run release:publish [-- release-notes.md]
// Приложения проверяют latest-<ОС>-<архитектура>.json последнего релиза и обновляются из него.
// Версию берём из package.json. На других ОС запустите ту же команду на том же коммите: файлы добавятся к релизу.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const repo = "EvilBorsch/sber-whisper";
const bundleDir = join(root, "src-tauri/target/release/bundle");
const outDir = join(root, "artifacts/releases");
const { version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const arch = { arm64: "aarch64", x64: "x86_64" }[process.arch];
const publishConfig = ["--config", "src-tauri/tauri.publish.conf.json"];

// update — файл, который скачивает и проверяет приложение; installer — то, что люди ставят руками.
const platform = {
  darwin: {
    target: "darwin",
    build: [
      ["bash", ["scripts/build-sidecar.sh"]],
      [
        "bash",
        ["scripts/with-macos-signing.sh", "npx", "tauri", "build", "--bundles", "app,dmg", ...publishConfig],
      ],
    ],
    update: { dir: "macos", suffix: ".app.tar.gz" },
    installer: { dir: "dmg", suffix: ".dmg" },
  },
  win32: {
    target: "windows",
    build: [["cmd", ["/c", "scripts\\windows-tauri-build.cmd", ...publishConfig]]],
    update: { dir: "nsis", suffix: "-setup.exe" },
  },
  linux: {
    target: "linux",
    build: [
      ["bash", ["scripts/build-sidecar.sh"]],
      ["npx", ["tauri", "build", "--bundles", "appimage,deb", ...publishConfig]],
    ],
    update: { dir: "appimage", suffix: ".AppImage" },
    installer: { dir: "deb", suffix: ".deb" },
  },
}[process.platform];

function fail(message) {
  console.error(`\n${message}`);
  process.exit(1);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", ...options });
  if (result.error || result.status !== 0) {
    fail(`Команда не выполнена: ${command} ${args.join(" ")}`);
  }
}

function read(command, args) {
  const result = spawnSync(command, args, { cwd: root, encoding: "utf8" });
  return result.status === 0 ? result.stdout.trim() : null;
}

// Собранный файл текущей версии: в папке могут лежать и прошлые сборки. У .app.tar.gz версии в имени нет.
function findBundle({ dir, suffix }) {
  const names = readdirSync(join(bundleDir, dir)).filter((name) => name.endsWith(suffix));
  const name = names.find((candidate) => candidate.includes(version)) ?? (suffix === ".app.tar.gz" && names[0]);
  return name ? join(bundleDir, dir, name) : fail(`Не найден ${suffix} версии ${version} в ${dir}`);
}

function stage(source, suffix) {
  const target = join(outDir, `sber-whisper_${version}_${platform.target}-${arch}${suffix}`);
  copyFileSync(source, target);
  return target;
}

const keyPath = join(homedir(), ".tauri/sber-whisper.key");
const keyPasswordPath = `${keyPath}.password`;
for (const path of [keyPath, keyPasswordPath]) {
  if (!existsSync(path)) {
    fail(`Нет файла ${path}. Скопируйте его с компьютера, где он создан: обновление с новым ключом приложения не примут.`);
  }
}
if (read("gh", ["auth", "status"]) === null) {
  fail("Войдите в GitHub: gh auth login");
}
if (read("git", ["status", "--porcelain", "--untracked-files=no"])) {
  fail("Есть незакоммиченные изменения. Релиз должен собираться из коммита.");
}
const commit = read("git", ["rev-parse", "HEAD"]);
run("git", ["fetch", "--quiet", "--tags", "origin"]);
if (!read("git", ["branch", "--remotes", "--contains", commit, "--list", "origin/main"])) {
  fail("Этого коммита нет в origin/main. Сначала отправьте его.");
}
const releaseJson = read("gh", ["release", "view", version, "--repo", repo, "--json", "isDraft"]);
const isPublished = releaseJson !== null && !JSON.parse(releaseJson).isDraft;
if (isPublished && read("git", ["rev-parse", `${version}^{commit}`]) !== commit) {
  fail(`Релиз ${version} уже собран из другого коммита. Поднимите версию в package.json или перейдите на тег ${version}.`);
}

for (const [command, args] of platform.build) {
  run(command, args, {
    env: {
      ...process.env,
      TAURI_SIGNING_PRIVATE_KEY: keyPath,
      TAURI_SIGNING_PRIVATE_KEY_PASSWORD: readFileSync(keyPasswordPath, "utf8").trim(),
    },
  });
}

mkdirSync(outDir, { recursive: true });
const updateBundle = findBundle(platform.update);
const updateAsset = stage(updateBundle, platform.update.suffix);
const assets = [updateAsset];
if (platform.installer) {
  assets.push(stage(findBundle(platform.installer), platform.installer.suffix));
}

const notesFile = process.argv[2] && resolve(process.argv[2]);
const manifest = join(outDir, `latest-${platform.target}-${arch}.json`);
writeFileSync(
  manifest,
  JSON.stringify(
    {
      version,
      notes: notesFile ? readFileSync(notesFile, "utf8") : "",
      pub_date: new Date().toISOString(),
      url: `https://github.com/${repo}/releases/download/${version}/${updateAsset.split(/[\\/]/).pop()}`,
      signature: readFileSync(`${updateBundle}.sig`, "utf8"),
    },
    null,
    2,
  ),
);

// Релиз остаётся черновиком, пока не загружено всё: иначе приложения увидели бы версию без файлов.
if (releaseJson === null) {
  const notes = notesFile ? ["--notes-file", notesFile] : ["--generate-notes"];
  run("gh", [
    ...["release", "create", version, "--repo", repo, "--draft", "--target", commit],
    ...["--title", `Sber Whisper ${version}`, ...notes],
  ]);
}
run("gh", ["release", "upload", version, "--repo", repo, "--clobber", ...assets]);
run("gh", ["release", "upload", version, "--repo", repo, "--clobber", manifest]);
if (!isPublished) {
  run("gh", ["release", "edit", version, "--repo", repo, "--target", commit, "--draft=false", "--latest"]);
}
console.log(`\nГотово: https://github.com/${repo}/releases/tag/${version}`);
