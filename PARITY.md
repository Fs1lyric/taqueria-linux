# Parity with instagram.com (desktop web)

Goal (2026-12-21): taqueria does everything Instagram's desktop website does. Features that exist only
in the phone app (Instants, posting from the camera, …) are out of scope: the web session can't reach them.

How to find a feature's requests: `cargo run --release -p net --example bundles_probe -- <path>` lists the
page's JS bundles; download them into a scratch folder and search for the `__d("Polaris…")` module, its
`…_instagramRelayOperation` doc id and its variables (see how notes music was done in `api.rs`). Every new
`Op` must be added to `docids::OPERATIONS` (a test enforces it). Test parsers with fixtures; never post on
the user's account from a test.

Looks covered (found by a code search on 2026-12-21, not checked feature by feature): feed, stories (view, like, reply), reels, explore, search, hashtags, locations, profiles
(grid, tagged, highlights, followers/following, mutual followers), saved + collections, comments, likes,
DMs (text, media, voice, reactions, replies, unsend, edit, requests, groups, calls), notes (text and music),
notifications, follow requests, block/restrict/mute/report, edit profile, archive viewing, multiple accounts.

## Batches (in order)

1. **Your own posts' menu**: delete (`PolarisAPIDeletePost`), edit caption, archive / unarchive, hide like
   count, turn commenting off/on, pin / unpin to profile. Small, high value.
2. **Create a post** (`PolarisCreation*`, ~50 modules): pick photos/videos from disk, carousel up to 20,
   crop (original / 1:1 / 4:5 / 16:9), caption, location, alt text, tag people, advanced settings (hide
   likes, comments off). Upload + configure. The biggest batch.
3. **Stories from desktop** (`PolarisStoryCreationActions`): upload a photo as a story, close friends option.
4. **Following / Favorites feeds** (`instagram.com/?variant=following|favorites`) and add/remove favorites.
5. **Close friends list** (`/accounts/close_friends/`): view, add, remove.
6. **Settings pages the web has**: privacy (private account), hidden words, blocked list, hide like counts
   for others, notification toggles, your activity (time, interactions), download your information link.
7. **Meta AI chats in DMs** (web shows them in the inbox).

Each batch: find the requests, fixture-test the parse and variables, build the UI, `cargo test --workspace`,
install, tell the user what to try on their account.
