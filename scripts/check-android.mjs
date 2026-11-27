// Kiểm vỏ Tauri cho Android khi chưa có JDK (A20): `cargo check` + `cargo clippy -D warnings` cho
// `-p pos-studio --target aarch64-linux-android` bằng clang của NDK. `--build` link thêm
// `libpos_studio_lib.so`. Không tải gì: thiếu SDK / NDK / target thì in hướng dẫn, thoát mã 2.
//
//   pnpm check:android            # check + clippy
//   pnpm check:android --build    # check + clippy + build --lib
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const TARGET = 'aarch64-linux-android';
const TARGET_ENV = TARGET.replaceAll('-', '_');
const repoRoot = resolve(fileURLToPath(new URL('..', import.meta.url)));
const args = process.argv.slice(2);
const unknown = args.filter((a) => a !== '--build');
if (unknown.length > 0) {
  console.error(`Tham số lạ: ${unknown.join(' ')}. Dùng: pnpm check:android [--build]`);
  process.exit(2);
}
const wantBuild = args.includes('--build');

function fail(message) {
  console.error(`\n[check:android] ${message}\n`);
  process.exit(2);
}

/** So sánh hai chuỗi phiên bản dạng `28.2.13676358` theo số. */
function compareVersions(a, b) {
  const pa = a.split('.').map((n) => Number.parseInt(n, 10) || 0);
  const pb = b.split('.').map((n) => Number.parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i += 1) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

function findSdk() {
  const candidates = [
    process.env.ANDROID_HOME,
    process.env.ANDROID_SDK_ROOT,
    process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, 'Android', 'Sdk'),
    process.env.HOME && join(process.env.HOME, 'Android', 'Sdk'),
    process.env.HOME && join(process.env.HOME, 'Library', 'Android', 'sdk'),
  ].filter(Boolean);
  const sdk = candidates.find((p) => existsSync(p));
  if (!sdk) {
    fail(
      'Không thấy Android SDK. Cài Android Studio (SDK Manager) hoặc đặt ANDROID_HOME, ví dụ\n' +
        '  %LOCALAPPDATA%\\Android\\Sdk',
    );
  }
  return sdk;
}

function findNdk(sdk) {
  if (process.env.NDK_HOME && existsSync(process.env.NDK_HOME)) return process.env.NDK_HOME;
  const dir = join(sdk, 'ndk');
  const versions = existsSync(dir)
    ? readdirSync(dir, { withFileTypes: true })
        .filter((d) => d.isDirectory() && /^\d+(\.\d+)*$/.test(d.name))
        .map((d) => d.name)
        .sort(compareVersions)
    : [];
  if (versions.length === 0) {
    fail(
      `Không thấy NDK trong ${dir}. Cài "NDK (Side by side)" bằng SDK Manager của Android Studio\n` +
        'hoặc đặt NDK_HOME.',
    );
  }
  return join(dir, versions[versions.length - 1]);
}

function hostTag() {
  if (process.platform === 'win32') return 'windows-x86_64';
  if (process.platform === 'darwin') return 'darwin-x86_64';
  return 'linux-x86_64';
}

/** API tối thiểu cho clang wrapper: theo `bundle.android.minSdkVersion` (A17). */
function minSdk() {
  try {
    const conf = JSON.parse(readFileSync(join(repoRoot, 'src-tauri', 'tauri.conf.json'), 'utf8'));
    const v = conf?.bundle?.android?.minSdkVersion;
    if (Number.isInteger(v)) return v;
  } catch {
    // dùng mặc định bên dưới
  }
  return 28;
}

function checkRustTarget() {
  const r = spawnSync('rustup', ['target', 'list', '--installed'], { encoding: 'utf8' });
  if (r.status !== 0 || r.error) return; // không có rustup: để cargo tự báo lỗi
  if (!r.stdout.split(/\r?\n/).includes(TARGET)) {
    fail(`Chưa cài target Rust ${TARGET}. Chạy:\n  rustup target add ${TARGET}`);
  }
}

/** Thư mục target dùng chung: worktree trong `<repo>/.claude/worktrees/x` dùng `<repo>/.claude/target`. */
function defaultTargetDir() {
  const marker = `${sep}.claude${sep}worktrees${sep}`;
  const idx = repoRoot.indexOf(marker);
  const main = idx >= 0 ? repoRoot.slice(0, idx) : repoRoot;
  return join(main, '.claude', 'target');
}

const sdk = findSdk();
const ndk = findNdk(sdk);
const bin = join(ndk, 'toolchains', 'llvm', 'prebuilt', hostTag(), 'bin');
const api = minSdk();
const exe = process.platform === 'win32' ? '.cmd' : '';
const clang = join(bin, `${TARGET}${api}-clang${exe}`);
const clangxx = join(bin, `${TARGET}${api}-clang++${exe}`);
const ar = join(bin, `llvm-ar${process.platform === 'win32' ? '.exe' : ''}`);
for (const tool of [clang, clangxx, ar]) {
  if (!existsSync(tool)) fail(`NDK ở ${ndk} thiếu ${tool}. Cài lại NDK bằng SDK Manager.`);
}
checkRustTarget();

const env = {
  ...process.env,
  ANDROID_HOME: sdk,
  NDK_HOME: ndk,
  [`CC_${TARGET_ENV}`]: clang,
  [`CXX_${TARGET_ENV}`]: clangxx,
  [`AR_${TARGET_ENV}`]: ar,
  [`CARGO_TARGET_${TARGET_ENV.toUpperCase()}_LINKER`]: clang,
  CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR || defaultTargetDir(),
};

console.log(`[check:android] SDK ${sdk}`);
console.log(`[check:android] NDK ${ndk} (API ${api})`);
console.log(`[check:android] CARGO_TARGET_DIR ${env.CARGO_TARGET_DIR}`);

const steps = [
  ['check', '-p', 'pos-studio', '--target', TARGET, '--all-targets'],
  ['clippy', '-p', 'pos-studio', '--target', TARGET, '--all-targets', '--', '-D', 'warnings'],
];
if (wantBuild) steps.push(['build', '-p', 'pos-studio', '--lib', '--target', TARGET]);

for (const step of steps) {
  console.log(`\n[check:android] cargo ${step.join(' ')}`);
  const r = spawnSync('cargo', step, { cwd: repoRoot, env, stdio: 'inherit' });
  if (r.error) fail(`Không chạy được cargo: ${r.error.message}`);
  if (r.status !== 0) process.exit(r.status ?? 1);
}
console.log('\n[check:android] OK');
