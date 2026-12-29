#!/usr/bin/env node
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';

const { arch, platform } = process;
if (platform === 'linux') {
  // The report is read only for its glibc version, so skip env var and network interface lookups.
  process.report.excludeEnv = true;
  process.report.excludeNetwork = true;
}
const gnu = platform === 'linux' && Boolean(process.report.getReport().header.glibcVersionRuntime);
const supported =
  ((platform === 'darwin' || gnu) && (arch === 'arm64' || arch === 'x64')) ||
  (platform === 'win32' && arch === 'x64');
if (!supported) {
  console.error(
    `ael: unsupported platform (${platform}/${arch}). Use macOS (arm64 or x64), glibc Linux (arm64 or x64), or Windows (x64).`,
  );
  process.exit(1);
}

const pkg = `@0xff-ai/ael-${platform}-${arch}${gnu ? '-gnu' : ''}`;
const exe = platform === 'win32' ? 'ael.exe' : 'ael';
let binary;
try {
  binary = createRequire(import.meta.url).resolve(`${pkg}/bin/${exe}`);
} catch (error) {
  if (error.code !== 'MODULE_NOT_FOUND') {
    throw error;
  }
  console.error(`ael: missing ${pkg}. Reinstall @0xff-ai/ael with optional dependencies enabled.`);
  process.exit(1);
}

const FORWARDED = platform === 'win32' ? ['SIGINT', 'SIGTERM'] : ['SIGINT', 'SIGTERM', 'SIGHUP'];
const child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });

// Forward termination signals instead of dying first and orphaning the native process.
for (const signal of FORWARDED) {
  process.on(signal, () => {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill(signal);
    }
  });
}

child.on('error', (error) => {
  console.error(`ael: ${error.message}`);
  process.exitCode = 1;
});

child.on('exit', (code, signal) => {
  if (signal) {
    if (platform === 'win32') {
      process.exitCode = 1;
      return;
    }
    // Re-raise the child's terminating signal on ourselves so callers observe the same status.
    // Drop the forwarding handlers first, otherwise this signal would re-enter them.
    for (const name of FORWARDED) {
      process.removeAllListeners(name);
    }
    process.kill(process.pid, signal);
  } else {
    process.exitCode = code ?? 1;
  }
});
