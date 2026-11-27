# Moving to Lumen from another reader

Every reader below can export your subscriptions as **OPML**. In Lumen:

1. Open **Settings › Library**.
2. Press **Import OPML…** and choose the file (or paste its address and
   press **Load**).
3. Lumen lists its folders and feeds. Feeds you already follow, and feeds
   listed twice, are marked and left out; every other feed starts chosen.
   Untick what you don't want (a folder's box chooses everything in it),
   then press **Import**.

Folders keep their nesting at any depth, and importing the same file again
adds nothing twice. Feeds you already follow are counted, not duplicated.
New feeds are fetched in the background, so entries appear within a minute or
so. A short report says how many feeds were added and which failed.

Only subscriptions move over. Starred and read state stay in the old reader,
because none of these readers export them in a standard format.

## From the first Lumen build (`legacy-v0`)

In the old app, export OPML (Import & export → Export OPML, nested folders),
then import the file into the new server. `rsshub://` routes keep working when
the new server has an RSSHub instance (`RSSHUB_URL`).

## Feedly

Open the left menu and choose **Organize** (the gear icon), then **OPML** →
**Export OPML**. Feedly's categories become folders.

## Inoreader

Go to **Preferences → Import/Export → Export → OPML**. Inoreader exports one
level of folders; tags aren't included.

## NetNewsWire

Choose **File → Export Subscriptions…**. Each account exports separately, so
import each file.

## Miniflux

Go to **Settings → Import → Export subscriptions**. Categories become folders.

## FreshRSS

Go to **Subscription management → Import / export → Export OPML**. Categories
become folders.

## Moving out again

**Settings › Library › Export OPML** writes your whole tree with its folders,
or one folder, one folder per view, or no folders at all. `rsshub://` feeds
are written as addresses on your RSSHub instance (without its access key), so
other readers can fetch them; untick **Write RSSHub routes as full
addresses** to keep `rsshub://`. Page-to-feed feeds only work in Lumen and
are left out. A folder's menu in the sidebar exports just that folder.
