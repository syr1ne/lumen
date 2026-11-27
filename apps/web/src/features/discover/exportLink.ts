// OPML export links (`GET /api/v1/opml` options). Kept apart from logic.ts:
// the sidebar's folder menu needs only this.

export type ExportLayout = "folders" | "views" | "flat";
export type ExportRsshub = "url" | "route";

export interface ExportOptions {
  folder?: number | undefined;
  layout: ExportLayout;
  rsshub: ExportRsshub;
  /** Hidden feeds too (only while they are unlocked). */
  includeHidden?: boolean | undefined;
}

/** The query for `GET /api/v1/opml` (only what differs from the defaults). */
export function exportQuery(o: ExportOptions): Record<string, string> {
  const q: Record<string, string> = {};
  if (o.folder != null) q.folder = String(o.folder);
  if (o.layout !== "folders") q.layout = o.layout;
  if (o.rsshub !== "url") q.rsshub = o.rsshub;
  if (o.includeHidden) q.include_hidden = "true";
  return q;
}

/** The export download link. */
export function exportHref(o: ExportOptions): string {
  const q = new URLSearchParams(exportQuery(o)).toString();
  return q ? `/api/v1/opml?${q}` : "/api/v1/opml";
}
