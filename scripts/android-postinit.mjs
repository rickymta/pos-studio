// Vá dự án Android do `tauri android init` sinh ra (src-tauri/gen/android). Chạy lại bao nhiêu lần
// cũng được; chạy sau mỗi lần sinh lại dự án.
//
//   node scripts/android-postinit.mjs            # vá
//   node scripts/android-postinit.mjs --check    # chỉ kiểm: thoát 1 khi còn chỗ chưa vá
//   node scripts/android-postinit.mjs --project <thư mục gen/android khác>
//
// Vá:
// - app/build.gradle.kts: bản release cũng cho HTTP cleartext (A16; mẫu của Tauri chỉ bật cho
//   debug, nên bản release không gọi được http://192.168.x.x trong LAN), `minSdk` khớp
//   `bundle.android.minSdkVersion` của tauri.conf.json (A17);
// - AndroidManifest.xml: `android:usesCleartextTraffic="${usesCleartextTraffic}"`, quyền
//   INTERNET và ACCESS_NETWORK_STATE.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = resolve(fileURLToPath(new URL('..', import.meta.url)));
const args = process.argv.slice(2);
const checkOnly = args.includes('--check');
const projectIdx = args.indexOf('--project');
const project =
  projectIdx >= 0 && args[projectIdx + 1]
    ? resolve(args[projectIdx + 1])
    : join(repoRoot, 'src-tauri', 'gen', 'android');

const CLEARTEXT = 'manifestPlaceholders["usesCleartextTraffic"] = "true"';
const CLEARTEXT_ATTR = 'android:usesCleartextTraffic="${usesCleartextTraffic}"';
const PERMISSIONS = ['android.permission.INTERNET', 'android.permission.ACCESS_NETWORK_STATE'];

function minSdk() {
  const conf = JSON.parse(readFileSync(join(repoRoot, 'src-tauri', 'tauri.conf.json'), 'utf8'));
  const v = conf?.bundle?.android?.minSdkVersion;
  if (!Number.isInteger(v)) throw new Error('tauri.conf.json thiếu bundle.android.minSdkVersion');
  return v;
}

/** Vị trí `}` đóng khối mở bằng `{` ở `open` (bỏ qua chuỗi đơn giản trong Kotlin). */
function closingBrace(text, open) {
  let depth = 0;
  let inString = false;
  for (let i = open; i < text.length; i += 1) {
    const c = text[i];
    if (inString) {
      if (c === '\\') i += 1;
      else if (c === '"') inString = false;
    } else if (c === '"') inString = true;
    else if (c === '{') depth += 1;
    else if (c === '}') {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/** Trả `{ text, problems }`: nội dung đã vá và danh sách chỗ chưa đúng trong bản gốc. */
function patchGradle(text, sdk) {
  const problems = [];
  let out = text;

  const header = /getByName\("release"\)\s*\{/.exec(out);
  if (!header) {
    throw new Error('app/build.gradle.kts không có khối getByName("release") { … }');
  }
  const open = header.index + header[0].length - 1;
  const close = closingBrace(out, open);
  if (close < 0) throw new Error('app/build.gradle.kts: khối release không đóng');
  const block = out.slice(open, close);
  const placeholder = /manifestPlaceholders\["usesCleartextTraffic"\]\s*=\s*"(\w*)"/.exec(block);
  if (!placeholder || placeholder[1] !== 'true') {
    problems.push('release chưa cho cleartext (usesCleartextTraffic)');
    if (placeholder) {
      const at = open + placeholder.index;
      out = out.slice(0, at) + CLEARTEXT + out.slice(at + placeholder[0].length);
    } else {
      const lineStart = out.lastIndexOf('\n', header.index) + 1;
      const indent = /^\s*/.exec(out.slice(lineStart))[0];
      out = `${out.slice(0, open + 1)}\n${indent}    ${CLEARTEXT}${out.slice(open + 1)}`;
    }
  }

  const min = /\bminSdk\s*=\s*(\d+)/.exec(out);
  if (!min) throw new Error('app/build.gradle.kts không có minSdk = …');
  if (Number(min[1]) !== sdk) {
    problems.push(`minSdk = ${min[1]}, cần ${sdk}`);
    out = out.slice(0, min.index) + `minSdk = ${sdk}` + out.slice(min.index + min[0].length);
  }
  return { text: out, problems };
}

function patchManifest(text) {
  const problems = [];
  let out = text;

  const manifestTag = /<manifest\b[^>]*>/.exec(out);
  if (!manifestTag) throw new Error('AndroidManifest.xml không có thẻ <manifest>');
  const missing = PERMISSIONS.filter(
    (p) => !new RegExp(`<uses-permission\\s+android:name="${p.replaceAll('.', '\\.')}"`).test(out),
  );
  if (missing.length > 0) {
    problems.push(`thiếu quyền ${missing.join(', ')}`);
    const at = manifestTag.index + manifestTag[0].length;
    const lines = missing.map((p) => `\n    <uses-permission android:name="${p}" />`).join('');
    out = out.slice(0, at) + lines + out.slice(at);
  }

  const app = /<application\b[^>]*>/.exec(out);
  if (!app) throw new Error('AndroidManifest.xml không có thẻ <application>');
  const attr = /android:usesCleartextTraffic="[^"]*"/.exec(app[0]);
  if (!attr || attr[0] !== CLEARTEXT_ATTR) {
    problems.push('<application> chưa có usesCleartextTraffic theo placeholder');
    const tag = attr
      ? app[0].replace(attr[0], CLEARTEXT_ATTR)
      : app[0].replace(/<application\b/, `<application\n        ${CLEARTEXT_ATTR}`);
    out = out.slice(0, app.index) + tag + out.slice(app.index + app[0].length);
  }
  return { text: out, problems };
}

function main() {
  if (!existsSync(project)) {
    console.error(
      `[android-postinit] Chưa có dự án Android ở ${project}.\n` +
        'Sinh bằng `pnpm tauri android init --ci` (cần JDK) rồi chạy lại script này.',
    );
    return 1;
  }
  const files = [
    {
      path: join(project, 'app', 'build.gradle.kts'),
      patch: (t) => patchGradle(t, minSdk()),
    },
    { path: join(project, 'app', 'src', 'main', 'AndroidManifest.xml'), patch: patchManifest },
  ];
  let pending = 0;
  for (const file of files) {
    if (!existsSync(file.path)) {
      console.error(`[android-postinit] Thiếu ${file.path}`);
      return 1;
    }
    const before = readFileSync(file.path, 'utf8');
    const eol = before.includes('\r\n') ? '\r\n' : '\n';
    const { text, problems } = file.patch(before.replaceAll('\r\n', '\n'));
    if (problems.length === 0) continue;
    pending += problems.length;
    for (const p of problems) console.log(`[android-postinit] ${file.path}: ${p}`);
    if (!checkOnly) writeFileSync(file.path, text.replaceAll('\n', eol));
  }
  if (pending === 0) {
    console.log('[android-postinit] Dự án Android đã được vá.');
    return 0;
  }
  if (checkOnly) {
    console.error('[android-postinit] Chưa vá. Chạy: node scripts/android-postinit.mjs');
    return 1;
  }
  console.log('[android-postinit] Đã vá.');
  return 0;
}

try {
  process.exit(main());
} catch (e) {
  console.error(`[android-postinit] ${e instanceof Error ? e.message : String(e)}`);
  process.exit(1);
}
