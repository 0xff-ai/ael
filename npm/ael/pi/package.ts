/**
 * The pi entry of `@0xff-ai/ael`: `pi install npm:@0xff-ai/ael` loads it.
 *
 * It runs the native binary from the package's platform dependency, the one `bin/ael.js`
 * launches, so the extension and the binary come from one release. Without that dependency,
 * it runs `ael` from `PATH`.
 */
import { createRequire } from "node:module";

import { createAelExtension } from "./ael.ts";

function packagedBinary(): string {
  const libc = process.platform === "linux" ? "-gnu" : "";
  const platformPackage = `@0xff-ai/ael-${process.platform}-${process.arch}${libc}`;
  try {
    return createRequire(import.meta.url).resolve(`${platformPackage}/bin/ael`);
  } catch {
    // npm skips an optional dependency for another platform or with --omit=optional.
    return "ael";
  }
}

export default createAelExtension({ bin: packagedBinary(), base: null });
