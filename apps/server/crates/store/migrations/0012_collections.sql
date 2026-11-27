-- Lists: a custom public address and a picture.
--
--   * `custom_slug` is an address the owner chooses (`/l/<custom_slug>`),
--     next to the random `share_slug`, which keeps working. Lower-case
--     letters, digits and single hyphens, 3 to 40 characters; reserved words
--     are refused by the API. Unique across lists, and the store refuses one
--     that equals another list's `share_slug`, so an address names one list.
--     Changing or clearing it retires the old address at once.
--   * `image_url` is an https picture shown on the public page and in its
--     RSS (`<image>`) and JSON Feed (`icon`).

ALTER TABLE lists
    ADD COLUMN custom_slug TEXT
        CHECK (custom_slug ~ '^[a-z0-9]([a-z0-9-]{1,38})[a-z0-9]$'
               AND custom_slug NOT LIKE '%--%'),
    ADD COLUMN image_url   TEXT
        CHECK (char_length(image_url) <= 2000);

CREATE UNIQUE INDEX lists_custom_slug ON lists (custom_slug) WHERE custom_slug IS NOT NULL;
