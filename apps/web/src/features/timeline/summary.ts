// What a list row shows as an entry's summary.

import { t } from "../../i18n";

/**
 * hnrss.org (Hacker News) summaries are only addresses and counts:
 * "Article URL: … Comments URL: … Points: 35 # Comments: 4". A row shows
 * them as "adventofcode.com · 35 points · 4 comments" instead.
 */
const HN =
  /^\s*Article URL:\s*(\S+)\s+Comments URL:\s*\S+(?:\s+Points:\s*(\d+))?(?:\s+#\s*Comments:\s*(\d+))?\s*$/;

export function rowSummary(summary: string): string {
  const hn = HN.exec(summary);
  if (!hn) return summary;
  const [, article = "", points, comments] = hn;
  let host = "";
  try {
    host = new URL(article).hostname.replace(/^www\./, "");
  } catch {
    host = article;
  }
  return [
    host,
    points === undefined
      ? ""
      : points === "1"
        ? t("timeline.hn_points_one")
        : t("timeline.hn_points", { n: points }),
    comments === undefined
      ? ""
      : comments === "1"
        ? t("timeline.hn_comments_one")
        : t("timeline.hn_comments", { n: comments }),
  ]
    .filter(Boolean)
    .join(" · ");
}
