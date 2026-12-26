/**
 * Shared POSIX path glob utilities used by `@tamesystems/kento/node` and `@tamesystems/kento/lint`.
 */

export function expandBraces(pattern) {
  const open = pattern.indexOf("{");
  if (open === -1) return [pattern];
  const close = pattern.indexOf("}", open + 1);
  if (close === -1) return [pattern];
  const prefix = pattern.slice(0, open);
  const suffix = pattern.slice(close + 1);
  const out = [];
  for (const part of pattern.slice(open + 1, close).split(",")) {
    out.push(...expandBraces(`${prefix}${part}${suffix}`));
  }
  return out;
}

export function globToRegExp(glob) {
  const norm = String(glob).replace(/\\/g, "/").replace(/^\.\//, "");
  let re = "^";
  for (let i = 0; i < norm.length; i++) {
    const ch = norm[i];
    if (ch === "*" && norm[i + 1] === "*") {
      if (norm[i + 2] === "/") {
        re += "(?:.*/)?";
        i += 2;
      } else {
        re += ".*";
        i += 1;
      }
    } else if (ch === "*") {
      re += "[^/]*";
    } else if (ch === "?") {
      re += "[^/]";
    } else if ("\\^$.|+()[]{}".includes(ch)) {
      re += `\\${ch}`;
    } else {
      re += ch;
    }
  }
  re += "$";
  return new RegExp(re);
}

export function compileGlobs(globs) {
  if (!Array.isArray(globs) || globs.length === 0) return [];
  return globs.flatMap(expandBraces).map(globToRegExp);
}

export function matchesAnyGlob(globs, relPath) {
  const regexes = compileGlobs(globs);
  if (regexes.length === 0) return false;
  const norm = String(relPath).replace(/\\/g, "/").replace(/^\.\//, "");
  return regexes.some((r) => r.test(norm));
}
