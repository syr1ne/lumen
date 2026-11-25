# Moving to Lumen from another reader

Every reader below can export your subscriptions as **OPML**. In Lumen:

1. Open **Import & export**. It's in the command palette (⌘K → "Import or export OPML…"), under **Settings → Data**, and on the upload button at the bottom left.
2. Choose the file.
3. Lumen shows every feed and folder in it. Feeds you already follow are greyed out.
4. Untick anything you don't want. The filter box plus **Matching** is handy for picking a few feeds out of a big file.
5. Press **Import**.

Folders keep their nesting at any depth. New feeds are fetched in the background, so entries appear within a minute or so.

Only subscriptions move over. Starred and read state stay in the old reader, because none of these readers export them in a standard format.

## Feedly

Open the left menu and choose **Organize** (the gear icon), then **OPML** → **Export OPML**. Feedly's categories become folders. A feed in several categories appears in each; Lumen keeps the first and skips the rest as duplicates.

## Inoreader

Go to **Preferences → Import/Export → Export → OPML**. Inoreader exports one level of folders, and tags aren't included. After importing, drag folders into each other to nest them again.

## Folo

Go to **Settings → Data control → Export subscriptions (OPML)**. Categories become folders, and `rsshub://` routes keep working. Lumen resolves them against your RSSHub instance, set under Settings → Feeds.

## NetNewsWire

Choose **File → Export Subscriptions…**. Each account exports separately, so import each file. Folders map one-to-one.

## Miniflux

Go to **Settings → Import → Export subscriptions**, or call `GET /v1/export` with your API key. Categories become folders.

## FreshRSS

Go to **Subscription management → Import / export → Export OPML**. Categories become folders.

## Moving out again

**Import & export → Export OPML** writes your whole tree. You can choose a structure:
- **nested folders**
- **one folder per view**, for readers that don't support nesting
- **no folders**

Tick **Write RSSHub routes as full URLs** if the other reader doesn't understand `rsshub://`. To export a single folder, right-click it.
