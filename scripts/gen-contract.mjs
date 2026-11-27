// Sinh contract/openapi.json từ pos-server rồi sinh src/lib/api/schema.d.ts.
// Viết bằng Node để chạy giống nhau trên PowerShell và bash.
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';

const cargo = spawnSync(
  'cargo',
  ['run', '-q', '-p', 'pos-api', '--bin', 'pos-server', '--', '--print-openapi'],
  { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] },
);
if (cargo.status !== 0) {
  console.error('cargo thất bại, không sinh được hợp đồng');
  process.exit(cargo.status ?? 1);
}
JSON.parse(cargo.stdout);
mkdirSync('contract', { recursive: true });
writeFileSync('contract/openapi.json', cargo.stdout);

const ts = spawnSync(
  'pnpm',
  ['exec', 'openapi-typescript', 'contract/openapi.json', '-o', 'src/lib/api/schema.d.ts'],
  { stdio: 'inherit', shell: true },
);
if (ts.status !== 0) process.exit(ts.status ?? 1);

// schema.d.ts được commit ở dạng đã qua prettier: định dạng luôn để sinh lại không tạo diff.
const fmt = spawnSync(
  'pnpm',
  ['exec', 'prettier', '--write', '--log-level', 'warn', 'src/lib/api/schema.d.ts'],
  { stdio: 'inherit', shell: true },
);
process.exit(fmt.status ?? 1);
