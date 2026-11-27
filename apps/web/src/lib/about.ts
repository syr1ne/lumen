// What the app says about itself: where it lives, and the details people
// paste into a bug report (Settings › About, the crash screen).

/** Lumen's source code (also in apps/server/Cargo.toml). */
export const REPO = "https://github.com/syr1ne/lumen";
export const RELEASES = `${REPO}/releases`;
export const NEW_ISSUE = `${REPO}/issues/new`;

/** Versions and the device, one per line: what a bug report needs. */
export function diagnostics(info: {
  web: string;
  server?: string | undefined;
  desktop?: string | undefined;
  /** The app's language. */
  language: string;
}): string {
  const nav = typeof navigator === "undefined" ? undefined : navigator;
  const screen =
    typeof window === "undefined"
      ? "?"
      : `${window.innerWidth}x${window.innerHeight} @${window.devicePixelRatio}x`;
  return [
    `Lumen web ${info.web}`,
    `Lumen server ${info.server ?? "?"}`,
    `Desktop app ${info.desktop ?? "no"}`,
    `Browser ${nav?.userAgent ?? "?"}`,
    `Language ${info.language} (browser ${nav?.language ?? "?"})`,
    `Screen ${screen}`,
  ].join("\n");
}

/** A crash's details: what failed, where, and the versions. */
export function crashDetails(error: unknown, about: string, path: string): string {
  let what = String(error);
  if (error instanceof Error) {
    const head = `${error.name}: ${error.message}`;
    // V8 stacks start with the message; others (Firefox, Safari) don't.
    what = error.stack ? (error.stack.startsWith(head) ? error.stack : `${head}\n${error.stack}`) : head;
  }
  return `${what}\n\nPage ${path}\n${about}`;
}
