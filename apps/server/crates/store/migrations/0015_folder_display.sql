-- How a folder's timeline looks (legacy dialogs.rs:271-294): the order of
-- its entries and the Pictures layout, each overriding the account's
-- preference for the folder, its subfolders and the feeds inside (the
-- nearest folder that sets one wins; clients walk the tree). NULL follows
-- the parent folder, then the account.

ALTER TABLE folders
    ADD COLUMN entry_order TEXT CHECK (entry_order IN ('newest', 'oldest')),
    ADD COLUMN pictures_layout TEXT CHECK (pictures_layout IN ('masonry', 'grid'));
