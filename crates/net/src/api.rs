//! Typed Instagram web calls on top of [`Net`]. Operation ids come from the web app's own bundles in
//! Instagram's web bundles (`__d("<Name>_instagramRelayOperation",…a.exports="<id>")`).
//! They change when Instagram deploys; a stale id shows up as a GraphQL error from `call`.
//!
//! Every method blocks the calling thread until the reply arrives: call them from a background task.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::{IG_APP_ID, Method, Net, session::{Tokens, form}};

/// `X-ASBD-ID`, a constant in the web app's JS (`__d("BDHeaderConfig",…var e="359341"`).
const ASBD_ID: &str = "359341";

/// (friendly name, doc id, goes to /graphql/query instead of /api/graphql)
pub type Op = (&'static str, &'static str, bool);
pub const FEED: Op = ("PolarisFeedTimelineRootV2Query", "29376573852004086", true);
pub const STORY_TRAY: Op = ("PolarisStoriesV3TrayContainerQuery", "38657722893875056", false);
pub const STORY_REEL: Op = ("PolarisStoriesV3ReelPageStandaloneQuery", "39989351314045574", false);
pub const INBOX: Op = ("PolarisDirectInboxQuery", "28881837051457834", false);
/// Older chats: the inbox's own query ignores `after`; the web pages with this one on the mailbox node.
pub const INBOX_PAGE: Op = ("IGDThreadListOffMsysPaginationQuery", "29461858216751557", false);
pub const THREAD_MESSAGES: Op = ("IGDMessageListOffMsysQuery", "29008944932098151", false);
/// What instagram.com runs when a chat opens; its answer carries the newest messages. The message
/// list above gets rate limited per account long before this does, so the newest page comes from here.
pub const THREAD_DETAIL: Op = ("IGDThreadDetailQuery", "29373939912287140", false);
pub const PROFILE_POSTS: Op = ("PolarisProfilePostsQuery", "29193435673644836", false);
/// Someone's note (`variables: {user_id}` → `xdt_get_inbox_tray_items`), from the profile's note bubble.
pub const NOTE: Op = ("PolarisProfileNoteBubbleQuery", "29225111580494134", false);
/// Everyone's notes above the inbox (`xdt_get_inbox_tray_items`, aliased `response`).
pub const INBOX_TRAY: Op = ("IGDInboxTrayQuery", "29231580869776032", false);
/// Song search in the note composer (`params: {browse_session_id, product: "music_notes", q}`).
pub const NOTES_MUSIC_SEARCH: Op = ("PolarisNotesMusicSearchQuery", "29278606831779411", false);
/// Post a note, text or music (`input: {additional_params: {note_create_params}, audience, inbox_tray_item_type}`).
pub const CREATE_NOTE: Op = ("usePolarisCreateInboxTrayItemSubmitMutation", "29178303421838503", false);
pub const COMMENT_LIKE: Op = ("usePolarisCommentLikeMutation", "25746541371686622", false);
pub const COMMENT_UNLIKE: Op = ("usePolarisCommentUnlikeMutation", "26466515576331833", false);
pub const COMMENT_DELETE: Op = ("PolarisCommentActionsDeleteMutation", "28973546118903529", false);
pub const STORY_LIKE: Op = ("usePolarisStoryLikesLikeMutation", "27194476610243621", false);
pub const STORY_UNLIKE: Op = ("usePolarisStoryLikesUnlikeMutation", "28216363747963539", false);
/// Reply to a story in DMs (`IGDMAPISendStoryShareReply`: `data` + `send_data`).
pub const STORY_REPLY: Op = ("IGDirectStoryShareReplyMutation", "29327482173525974", false);
/// The "Requests" folder; same mailbox shape as the inbox, root `get_slide_mailbox`.
pub const REQUESTS: Op = ("IGDMessageRequestLeftRailStandaloneQuery", "29465219153087649", false);
pub const ACCEPT_REQUEST: Op = ("useIGDirectAcceptMessageRequestMutation", "36571001125823973", false);
pub const TAGGED: Op = ("PolarisProfileTaggedTabContentQuery", "29462508743399625", false);
pub const REPOSTS: Op = ("PolarisProfileRepostsTabContentQuery", "30011118555161182", false);
/// The next page of reposts: `id` and `max_id` (the previous page's `repost_next_max_id`).
pub const REPOSTS_MORE: Op = ("PolarisProfileRepostsTabContentRefetchQuery", "29137521782584782", false);
/// Search results grid (hashtags: `query: "#tag"`), `xdt_fbsearch__top_serp_graphql.edges[].node.items[]`.
pub const KEYWORD_POSTS: Op = ("PolarisKeywordSearchExplorePageRelayPaginationQuery", "28175842718758182", false);
pub const LOCATION_POSTS: Op = ("PolarisLocationPageTabContentQuery", "29385585161069519", false);
/// Repost to your profile (`audience: 7, note_style: 13` as the web sends) and undo it.
pub const REPOST: Op = ("usePolarisCreateMediaRepostMutation", "27933176649688558", false);
pub const UNREPOST: Op = ("usePolarisDeleteMediaRepostByMediaIDMutation", "40277763751837685", false);
/// Send a post to a chat (`IGDMAPISendMediaShare`: `data.media_id` + `send_data`).
pub const MEDIA_SHARE: Op = ("IGDirectMediaShareMutation", "29164221929874709", false);
/// Send an uploaded photo / video / voice clip (`attachment_fbid` from `/ajax/mercury/upload.php`).
pub const MEDIA_SEND: Op = ("IGDirectMediaSendMutation", "28887524104237595", false);
/// GIF / sticker search (`search_query`) → `xig_igd_stickers_query.sections.edges[].node.stickers`.
pub const GIFS: Op = ("IGDComposerRichContentGifsV2Query", "26614196041607789", false);
pub const STICKERS: Op = ("IGDComposerRichContentStickersV2Query", "27793508156903587", false);
/// Send a GIF or sticker by id (`IGDMAPISendThirdPartyGIF` / `…Sticker`).
pub const ANIMATED_SEND: Op = ("IGDirectAnimatedMediaSendMutation", "28875993872054115", false);
pub const REELS: Op = ("PolarisClipsTabDesktopPaginationQuery", "29520951424206923", false);
pub const COLLECTIONS: Op = ("PolarisSavedCollectionPickerQuery", "29115677831365401", false);
pub const PIN_THREAD: Op = ("useIGDPinThreadMutation", "26491513390471063", false);
pub const UNPIN_THREAD: Op = ("useIGDUnpinThreadMutation", "26719492947719993", false);
pub const MUTE_THREAD: Op = ("useIGDMuteThreadMutation", "27113115288379422", false);
pub const DELETE_THREAD: Op = ("IGDInboxInfoDeleteThreadDialogOffMsysMutation", "35352443081068612", false);
pub const EDIT_MESSAGE: Op = ("IGDirectEditMessageMutation", "28951492551202915", false);
pub const FORWARD_MEDIA: Op = ("IGDMediaForwardPublisherMutation", "29536362899300769", false);
pub const SEND_TEXT: Op = ("IGDirectTextSendMutation", "28737274835943013", false);
/// Comments under a post (`variables: {media_id}`, from PolarisFeedCommentsDialog.entrypoint).
pub const COMMENTS: Op = ("PolarisPostCommentsContainerQuery", "28967752479583802", false);
pub const PROFILE: Op = ("PolarisProfilePageContentQuery", "29609640381972919", false);
pub const HIGHLIGHTS: Op = ("PolarisProfileStoryHighlightsTrayContentQuery", "26970053832668570", false);
pub const ACTIVITY: Op = ("PolarisActivityFeedStoriesViewQuery", "29714830424787173", false);
pub const SUGGESTED: Op = ("PolarisSuggestedUserListQuery", "26631847903179252", false);
/// "Liked by" dialog (`PolarisLikedByListDialogRoot.entrypoint`: `{media_id, show_story_rings}`).
pub const LIKERS: Op = ("PolarisPostLikedByListDialogQuery", "28992206833783970", false);
/// Followers / following modal (`PolarisFollowListModal.entrypoint`: `{isFollowerList, query, userID}`).
pub const FOLLOW_LIST: Op = ("usePolarisGetFollowListQuery", "40819242737691319", false);
/// The search box (`PolarisSearchBoxContainer.next.react` refetch).
pub const SEARCH: Op = ("PolarisSearchBoxRefetchableQuery", "27706427925724183", false);
// Account actions. All are `is_fully_www_executable` (→ /api/graphql); variables as the web app sends them.
pub const LIKE: Op = ("usePolarisLikeMediaXIGLikeMutation", "27182485238052618", false);
pub const UNLIKE: Op = ("usePolarisLikeMediaXIGUnlikeMutation", "27345296031770102", false);
pub const SAVE: Op = ("usePolarisSaveMediaSaveMutation", "27365486596441074", false);
pub const UNSAVE: Op = ("usePolarisSaveMediaUnsaveMutation", "27371251859134880", false);
pub const COMMENT: Op = ("usePolarisCommentCreateMutation", "39617891021192323", false);
pub const FOLLOW: Op = ("usePolarisFollowUserFollowMutation", "30480713304862233", false);
pub const UNFOLLOW: Op = ("usePolarisFollowUserUnfollowMutation", "25174972798866458", false);
pub const REACT: Op = ("IGDirectReactionSendMutation", "28788023287533800", false);
pub const MARK_READ: Op = ("useIGDMarkThreadAsReadMutation", "27399783383056109", false);
pub const STORY_SEEN: Op = ("PolarisStoriesV3SeenMutation", "26234228992942885", false);

/// Relay "provided variables": values the web app's `*.relayprovider` modules return. Constants are
/// copied from those modules / the SSR preloader; gate-backed ones come from the live page.
fn feed_flags(v: &mut Value) {
    for (k, on) in [
        ("PolarisAdDebugToolEnabled", false),
        ("PolarisDSA16EntrypointEnabled", false),
        ("PolarisMultiCaptionCarouselEnabled", false),
        ("PolarisProductTagIndicatorEnabled", false),
        ("PolarisReelsRecoDebugOverlayEnabled", false),
        ("PolarisShortDramaEnabled", true),
        ("PolarisSuggestedUserFeedUnitCardsEnabled", true),
        ("PolarisThreadsStyleCommentsEnabled", false),
    ] {
        v[format!("__relay_internal__pv__{k}relayprovider")] = on.into();
    }
}

fn profile_flags(v: &mut Value, t: &Tokens) {
    for (k, on) in [
        ("PolarisMultiCaptionCarouselEnabled", false),
        ("PolarisProductTagIndicatorEnabled", false),
        ("PolarisReelsRecoDebugOverlayEnabled", false),
        ("PolarisSEOIsCrawler", t.gate("27688")),
        ("PolarisShortDramaEnabled", true),
        ("PolarisThreadsStyleCommentsEnabled", false),
    ] {
        v[format!("__relay_internal__pv__{k}relayprovider")] = on.into();
    }
}

fn inbox_flags(v: &mut Value, t: &Tokens) {
    v["__relay_internal__pv__IGDIsProfessionalAccountGKrelayprovider"] = t.gate("10037").into();
    v["__relay_internal__pv__IGDMaxUnreadMessagesCountrelayprovider"] = 5.into();
    v["__relay_internal__pv__IGDPinnedThreadsRenderEnabledGKrelayprovider"] = t.gate("784").into();
    v["__relay_internal__pv__IGDThreadListActionsEnabledGKrelayprovider"] = t.gate("17816").into();
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub url: String,
    pub width: u32,
    pub height: u32,
    /// Smaller renditions of the same crop as `(width, height, url)`, smallest first, so a small
    /// tile can download a small file instead of the original.
    pub smaller: Vec<(u32, u32, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub id: String,
    /// Numeric media id (`pk`), which the comments query takes.
    pub pk: String,
    pub code: String,
    pub username: String,
    /// The author's numeric id (`user.pk`), needed to open their profile.
    pub user_id: String,
    pub avatar_url: String,
    pub caption: String,
    pub like_count: u64,
    pub comment_count: u64,
    /// `media_repost_count`
    pub repost_count: u64,
    /// `reshare_count` (sends to DMs/stories)
    pub share_count: u64,
    pub has_liked: bool,
    pub taken_at: i64,
    /// 1 image, 2 video, 8 carousel.
    pub media_type: u8,
    /// Largest candidate; for carousels, the first slide's.
    pub image: Option<Image>,
    pub carousel_count: u32,
    /// Carousel: every slide's uncropped image, the first included. Empty for a single photo/video.
    pub slides: Vec<Image>,
    /// The author's blue check (`user.is_verified`).
    pub is_verified: bool,
    /// Playable MP4 for videos and reels (`video_versions[0]`; a carousel's first video slide).
    pub video_url: Option<String>,
}

/// A person in a list (likers, followers, search results).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UserRef {
    pub pk: String,
    pub username: String,
    pub full_name: String,
    pub avatar_url: String,
    pub is_verified: bool,
    /// `friendship_status.following`, when the response includes it.
    pub you_follow: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayReel {
    pub id: String,
    pub username: String,
    pub avatar_url: String,
    pub seen: bool,
    /// An unseen close-friends ("besties") story: Instagram rings it green.
    pub close: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InboxThread {
    /// `thread_fbid`, the id the message queries take.
    pub id: String,
    /// Instagram's own thread id (`thread_key`).
    pub thread_key: String,
    pub title: String,
    pub usernames: Vec<String>,
    /// Profile photo URL per entry of `usernames`.
    pub avatar_urls: Vec<String>,
    /// Numeric user id per entry of `usernames`.
    pub user_ids: Vec<String>,
    pub last_activity_ms: i64,
    pub unread: bool,
    pub muted: bool,
    /// Your own messaging id in this thread; messages with this `sender_fbid` are yours.
    pub viewer_fbid: String,
    /// The newest message the inbox query includes, for the row preview.
    pub last_message: Option<DirectMessage>,
    /// "Liked your message" / "Reacted 💞 to your message", when a reaction is newer than that.
    pub reaction_preview: Option<String>,
    pub is_group: bool,
    pub pinned: bool,
    /// Your own read watermark (ms); 0 when unknown.
    pub viewer_read_ms: i64,
    /// Newest read-receipt watermark (ms) of anyone in the thread but you; 0 when unknown.
    pub seen_by_others_ms: i64,
    /// A group's custom photo, if it has one.
    pub image_url: String,
    /// Chat nicknames per entry of `usernames` ("" = none), and yours.
    pub nicknames: Vec<String>,
    /// Messaging id per entry of `usernames` (activity status is keyed by it).
    pub user_fbids: Vec<String>,
    /// The id typing events carry (`thread_id`; not `id` or `thread_key`).
    pub thread_id: String,
    pub viewer_nickname: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DirectMessage {
    pub id: String,
    pub sender_fbid: String,
    /// Typed text; `None` for photos, voice notes and the like.
    pub text: Option<String>,
    pub timestamp_ms: i64,
    /// Photo, video (its still) or sticker.
    pub media: Option<DmMedia>,
    /// Voice note length.
    pub audio_ms: Option<u64>,
    /// Voice note file.
    pub audio_url: Option<String>,
    /// Instagram's own one-line description (`igd_snippet`), for anything Lumen doesn't draw.
    pub snippet: String,
    /// (emoji, reactor's messaging id), one per person who reacted.
    pub reactions: Vec<(String, String)>,
    /// A GIF / cutout sticker (drawn without a bubble).
    pub sticker: bool,
    /// A shared post, reel or profile card.
    pub share: Option<DmShare>,
    /// A reply to a story / repost / note: Instagram's line ("Replied to your repost") and the
    /// quoted thing's thumbnail url. The message's own text is the reply.
    pub quote: Option<(String, String)>,
    /// View-once (`Some(false)`) or view-twice / replayable (`Some(true)`) photo or video.
    pub view_once: Option<bool>,
    pub sender_username: String,
    pub sender_avatar: String,
    pub sender_id: String,
    /// The sender's nickname in this chat (`sender.name`; group nicknames).
    pub sender_name: String,
    /// The message this one replies to: (its sender's messaging id, nickname, text).
    pub reply: Option<(String, String, String)>,
    /// That message's id (`replied_to_message_id`).
    pub reply_id: Option<String>,
    /// "Reacted ❤ to your message" log entries; Instagram doesn't show them as bubbles.
    pub log: bool,
    /// A call-log row (`IG_VIDEO_CALL_XMAT`): Instagram's own wording, e.g. "Audio call ended".
    pub call: Option<String>,
    /// Instagram's own line for a chat event (someone added or removed, group renamed, …).
    pub admin: Option<String>,
}

/// A GIF or sticker search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Gif {
    pub id: String,
    /// GIFs come as MP4; stickers as animated WebP (`webp_url`, which also decodes as a still).
    pub mp4_url: String,
    pub webp_url: String,
    pub width: u32,
    pub height: u32,
    pub alt: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DmShare {
    /// Author / account name (`header_title_text`).
    pub title: String,
    /// Caption or description under the card.
    pub text: String,
    pub preview_url: String,
    pub width: u32,
    pub height: u32,
    pub author_avatar: String,
    /// `REEL`, `INSTAGRAM_ICON`, … (`preview_image_decoration_type`).
    pub decoration: String,
    /// Media id of the shared post / reel, when it is one.
    pub target_id: String,
    pub target_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DmMedia {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub video: bool,
    /// The playable file, for videos.
    pub video_url: Option<String>,
    /// Instagram's id of the attachment (forwarding).
    pub fbid: String,
    /// Animated WebP of a GIF / sticker.
    pub animated: Option<String>,
}

/// A profile header, for you or anyone else.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub user_id: String,
    pub username: String,
    pub full_name: String,
    pub biography: String,
    pub avatar_url: String,
    pub posts: u64,
    pub followers: u64,
    pub following: u64,
    pub is_private: bool,
    /// Your follow request to this private account is pending.
    pub requested: bool,
    pub is_verified: bool,
    /// You follow them.
    pub you_follow: bool,
    /// People you follow who follow them ("Followed by a, b + 3 more").
    pub mutual_count: u64,
}

/// A story highlight on a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    /// `highlight:<id>`, the reel id the story query takes.
    pub id: String,
    pub title: String,
    pub cover_url: String,
}

/// A comment under a post.
#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub id: String,
    pub username: String,
    pub user_id: String,
    pub avatar_url: String,
    pub text: String,
    pub created_at: i64,
    pub likes: u64,
    pub replies: u64,
    /// A GIF or sticker comment: (animation url on Instagram's CDN, width, height).
    pub gif: Option<(String, u32, u32)>,
}

/// One notification row.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub id: String,
    pub username: String,
    /// The person's numeric id, when the notification is about a person.
    pub user_id: String,
    pub avatar_url: String,
    /// Full sentence as Instagram writes it, usually starting with the username.
    pub text: String,
    pub timestamp: i64,
    pub thumbnail_url: Option<String>,
    /// For follow notifications: whether you follow them back.
    pub following: Option<bool>,
    /// The post (or story frame) it's about, as `{pk}_{owner}`.
    pub media_id: Option<String>,
    /// A story notification's reel (`archiveDay:…` or a user id) and the frame in it.
    pub story: Option<(String, String)>,
    /// In Instagram's "new" section (unseen).
    pub is_new: bool,
}

/// One "Suggested for you" entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub user_id: String,
    pub username: String,
    pub full_name: String,
    pub avatar_url: String,
    /// "Followed by x + 2 more", as Instagram phrases it.
    pub context: String,
    pub facepile_urls: Vec<String>,
    pub following: bool,
}

pub struct Client {
    net: Net,
    tokens: Mutex<Option<Tokens>>,
    /// Held while the home page is fetched for tokens, so parallel first calls fetch it once.
    refreshing: Mutex<()>,
    doc_ids: std::sync::Arc<crate::docids::DocIds>,
    /// Queries Instagram answered "Rate limit exceeded": not sent again until then, and the next wait.
    cooldown: Mutex<std::collections::HashMap<&'static str, (std::time::Instant, std::time::Duration)>>,
    /// Where the home page is saved between launches (see [`Client::save_tokens_at`]).
    saved_page: Mutex<Option<std::path::PathBuf>>,
}

impl Client {
    pub fn new(net: Net) -> Self {
        Client { net, tokens: Mutex::new(None), refreshing: Mutex::new(()), doc_ids: Default::default(), cooldown: Default::default(), saved_page: Mutex::new(None) }
    }

    /// Keep the home page the tokens come from at `path`, and start from it on the next launch.
    pub fn save_tokens_at(&self, path: std::path::PathBuf) {
        *self.saved_page.lock().unwrap() = Some(path);
    }

    pub fn net(&self) -> &Net {
        &self.net
    }

    /// Current tokens, fetching the home page HTML when missing or older than 12 h.
    pub fn tokens(&self) -> Result<Tokens, String> {
        let fresh = || self.tokens.lock().unwrap().as_ref().filter(|t| !t.stale()).cloned();
        if let Some(t) = fresh() {
            return Ok(t);
        }
        // Feed, stories and suggestions start together: one fetches, the others wait and reuse it.
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = fresh() {
            return Ok(t);
        }
        // First call this launch: the page saved last time, if it is recent. Auth failures refetch.
        let first = self.tokens.lock().unwrap().is_none();
        let path = self.saved_page.lock().unwrap().clone();
        if let Some(t) = path.filter(|_| first).and_then(|p| crate::session::load_saved(&p)) {
            *self.tokens.lock().unwrap() = Some(t.clone());
            self.doc_ids.ensure(&t.revision(), t.page());
            return Ok(t);
        }
        self.refresh_tokens()
    }

    fn refresh_tokens(&self) -> Result<Tokens, String> {
        let r = recv(self.net.request(Method::Get, "/", None, &[("accept", "text/html")]))?;
        let saved = self.saved_page.lock().unwrap().clone();
        let t = Tokens::parse(&r.body).ok_or_else(|| {
            if (200..300).contains(&r.status) {
                crate::health::signed_out();
                if let Some(p) = &saved {
                    crate::session::forget_saved(p);
                }
            }
            format!("home page had no session tokens (HTTP {}); signed out?", r.status)
        })?;
        *self.tokens.lock().unwrap() = Some(t.clone());
        if let Some(p) = &saved {
            crate::session::save_page(p, &r.body);
        }
        // Instagram's deploys rotate doc ids; refresh them (cached per build) in the background.
        self.doc_ids.ensure(&t.revision(), t.page());
        Ok(t)
    }

    /// One cheap request (the home page) to see whether we're back online and signed in.
    pub fn ping(&self) -> Result<(), String> {
        self.refresh_tokens().map(|_| ())
    }

    /// One GraphQL operation. On an auth-looking failure the tokens are refreshed and it retries once.
    pub fn call(&self, op: Op, variables: &Value) -> Result<Value, String> {
        // Rate limited: answer from here instead of asking again. Polling, hover preloads and
        // retries would otherwise keep the limit going.
        let now = std::time::Instant::now();
        if let Some((until, _)) = self.cooldown.lock().unwrap().get(op.0).filter(|(until, _)| *until > now) {
            crate::health::rate_limited(*until - now);
            return Err(format!("{}: rate limited", op.0));
        }
        let r = self.call_inner(op, variables);
        let mut cd = self.cooldown.lock().unwrap();
        match &r {
            // 1 min, doubling up to 15 min while it keeps happening.
            // A request that was already in flight when the pause began doesn't double it.
            Err(e) if e.contains("Rate limit") && cd.get(op.0).is_none_or(|(until, _)| *until <= now) => {
                let wait = cd.get(op.0).map_or(std::time::Duration::from_secs(60), |(_, w)| (*w * 2).min(std::time::Duration::from_secs(900)));
                cd.insert(op.0, (now + wait, wait));
                crate::health::rate_limited(wait);
                eprintln!("[api] {} rate limited; pausing it {}s", op.0, wait.as_secs());
            }
            Ok(_) => {
                cd.remove(op.0);
            }
            Err(_) => {}
        }
        r
    }

    fn call_inner(&self, op: Op, variables: &Value) -> Result<Value, String> {
        match self.call_once(op, variables, &self.tokens()?) {
            Err(e) if e.starts_with("auth:") => self.call_once(op, variables, &self.refresh_tokens()?),
            // Instagram just shipped a build and its new variables are still being resolved:
            // wait for that, then try once more.
            Err(e) if e.contains("missing_required_variable_value") && self.doc_ids.wait_ready(std::time::Duration::from_secs(30)) => self.call_once(op, variables, &self.tokens()?),
            r => r,
        }
    }

    fn call_once(&self, (name, captured_doc, distillery): Op, variables: &Value, t: &Tokens) -> Result<Value, String> {
        // Current doc id: resolved from the live bundles, else preloaded by the page, else the Dec 1 capture.
        let live_doc = self.doc_ids.get(name).or_else(|| t.preloaded(name).map(|(d, _)| d));
        let doc_id = live_doc.as_deref().unwrap_or(captured_doc);
        // Provided variables are feature flags shared across queries; the live page's feed preload
        // carries their current values (Instagram flips them between deploys), so they win for any query.
        let mut variables = variables.clone();
        if let (Some(vars), Some((_, page))) = (variables.as_object_mut(), t.preloaded(FEED.0)) {
            for (k, v) in page.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("__relay_internal__pv__")) {
                if let Some(slot) = vars.get_mut(k) {
                    *slot = v.clone();
                }
            }
        }
        // Required provided variables of this build that the caller didn't set (new flags appear
        // between deploys): value them from the live page's gates/knobs.
        if let Some(vars) = variables.as_object_mut() {
            for (key, rule) in self.doc_ids.provided(name) {
                if !vars.contains_key(&key) {
                    let value = match rule.split_once(':') {
                        Some(("gkx", id)) => Value::Bool(t.gate(id)),
                        Some(("knob", id)) => Value::Bool(t.knob(id)),
                        Some(("const", v)) => serde_json::from_str(v).unwrap_or(Value::Bool(false)),
                        _ => Value::Bool(false),
                    };
                    vars.insert(key, value);
                }
            }
        }
        let variables = &variables;
        let vars = variables.to_string();
        let jazoest = t.jazoest();
        let body = form(&[
            ("av", &t.actor_id),
            ("__user", "0"),
            ("__a", "1"),
            ("fb_dtsg", &t.fb_dtsg),
            ("jazoest", &jazoest),
            ("lsd", &t.lsd),
            ("fb_api_caller_class", "RelayModern"),
            ("fb_api_req_friendly_name", name),
            ("server_timestamps", "true"),
            ("variables", &vars),
            ("doc_id", doc_id),
        ]);
        let path = if distillery { "/graphql/query" } else { "/api/graphql" };
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("x-fb-friendly-name", name),
            ("x-fb-lsd", t.lsd.as_str()),
            ("x-asbd-id", ASBD_ID),
            ("x-ig-app-id", IG_APP_ID),
            ("x-ig-d", "www"),
        ];
        let r = recv(self.net.request(Method::Post, path, Some(body), &headers))?;
        // Some endpoints prefix JSON with an anti-hijacking guard.
        let text = r.body.trim_start_matches("for (;;);");
        let v: Value = serde_json::from_str(text).map_err(|_| format!("{name}: HTTP {} with a non-JSON body ({} bytes)", r.status, r.body.len()))?;
        if r.status == 401 || r.status == 403 || v["error"].as_i64().is_some_and(|c| (1357001..=1357004).contains(&c)) {
            return Err(format!("auth: {name}: HTTP {}", r.status));
        }
        if let Some(errs) = v["errors"].as_array().filter(|e| !e.is_empty()) {
            let msg = errs[0]["message"].as_str().or(errs[0]["summary"].as_str()).unwrap_or("unknown error");
            return Err(format!("{name}: {msg}"));
        }
        if !(200..300).contains(&r.status) {
            return Err(format!("{name}: HTTP {}", r.status));
        }
        Ok(v)
    }

    pub fn feed(&self, after: Option<&str>) -> Result<Page<Post>, String> {
        Ok(parse_feed(&self.feed_raw(after)?))
    }

    pub fn feed_raw(&self, after: Option<&str>) -> Result<Value, String> {
        let t = self.tokens()?;
        let data = json!({
            "device_id": t.analytics_device_id.clone().unwrap_or_default(),
            "is_async_ads_double_request": "0",
            "is_async_ads_in_headload_enabled": "0",
            "is_async_ads_rti": "0",
            "rti_delivery_backend": "0",
        });
        let (op, mut vars) = match after {
            None => (FEED, json!({ "data": data, "first": 12, "variant": "home" })),
            // The root query takes `after` too, and its doc id stays fresh via the page preloader; the
            // separate pagination query isn't preloaded on the home page, so its captured id went stale.
            Some(c) => (FEED, json!({ "after": c, "before": null, "data": data, "first": 12, "last": null, "variant": "home" })),
        };
        feed_flags(&mut vars);
        // The live page's preloaded feed variables are authoritative: Instagram changes the provided
        // variables between deploys. Both feed queries take the same ones.
        if let Some((_, page_vars)) = t.preloaded(FEED.0) {
            if let Some(m) = page_vars.as_object() {
                for (k, v) in m.iter().filter(|(k, _)| k.starts_with("__relay_internal__pv__")) {
                    vars[k] = v.clone();
                }
                if after.is_none() {
                    vars["data"] = page_vars["data"].clone();
                }
            }
        }
        self.call(op, &vars)
    }

    pub fn story_tray(&self) -> Result<Vec<TrayReel>, String> {
        let v = self.call(STORY_TRAY, &json!({ "data": { "is_following_feed": false, "reason": "web_home" } }))?;
        Ok(parse_tray(&v))
    }

    pub fn inbox(&self) -> Result<Page<InboxThread>, String> {
        Ok(parse_inbox(&self.inbox_raw()?))
    }

    pub fn comments_raw(&self, media_pk: &str) -> Result<Value, String> {
        let t = self.tokens()?;
        let mut vars = json!({ "media_id": media_pk });
        // Provided variables from PolarisPostCommentsContainerQuery$Parameters. The two `qex` ones
        // aren't in the page HTML (loaded later), and a missing qex value reads as false.
        for (k, on) in [
            ("PolarisIsLoggedIn", t.gate("4150")),
            ("PolarisIsMobileWeb", t.gate("10887")),
            ("PolarisLikedByAuthorBadgeEnabled", false),
            ("PolarisPinnedCommentsEnabled", false),
            ("PolarisThreadsStyleCommentsEnabled", t.gate("23962")),
        ] {
            vars[format!("__relay_internal__pv__{k}relayprovider")] = on.into();
        }
        self.call(COMMENTS, &vars)
    }

    /// Replies under one comment, oldest first — the web app's `PolarisAPIGetChildComments`.
    pub fn replies(&self, media_pk: &str, comment_pk: &str) -> Result<Vec<Comment>, String> {
        // Both ids are numeric; refuse anything else rather than build an odd path.
        if !media_pk.bytes().all(|b| b.is_ascii_digit()) || !comment_pk.bytes().all(|b| b.is_ascii_digit()) || comment_pk.is_empty() {
            return Err("bad media or comment id".into());
        }
        let r = recv(self.net.api_get(&format!("/api/v1/media/{media_pk}/comments/{comment_pk}/child_comments/")))?;
        if r.status != 200 {
            return Err(format!("replies: HTTP {}", r.status));
        }
        let v: Value = serde_json::from_str(&r.body).map_err(|_| "replies: non-JSON body".to_owned())?;
        Ok(parse_replies(&v))
    }

    pub fn comments(&self, media_pk: &str) -> Result<Vec<Comment>, String> {
        Ok(parse_comments(&self.comments_raw(media_pk)?))
    }

    /// Notifications. `mark_as_seen` is always false: reading them in Lumen leaves Instagram's
    /// unread state alone.
    pub fn activity_raw(&self) -> Result<Value, String> {
        self.call(ACTIVITY, &json!({ "inbox_request_data": {}, "pending_request_data": {}, "mark_as_seen": false }))
    }

    pub fn activity(&self) -> Result<Vec<Activity>, String> {
        Ok(parse_activity(&self.activity_raw()?))
    }

    pub fn suggested(&self, count: u32) -> Result<Vec<Suggestion>, String> {
        Ok(parse_suggested(&self.suggested_raw(count)?))
    }

    /// "Suggested for you", as the home page's right rail requests it.
    pub fn suggested_raw(&self, count: u32) -> Result<Value, String> {
        self.call(SUGGESTED, &json!({
            "data": { "max_id": "", "max_number_to_display": count, "module": "discover_people", "paginate": true },
            "showMutualFollowersContext": true,
        }))
    }

    /// The inbox response as JSON (for debugging shape changes).
    pub fn inbox_raw(&self) -> Result<Value, String> {
        self.inbox_raw_after(None)
    }

    /// The inbox, or the chats after `after` (the previous page's cursor). Like the feed, the root
    /// query takes `after` itself.
    /// `after` is `parse_inbox`'s cursor: "<mailbox id>|<relay cursor>".
    pub fn inbox_raw_after(&self, after: Option<&str>) -> Result<Value, String> {
        let t = self.tokens()?;
        if let Some((mailbox, cursor)) = after.and_then(|a| a.split_once('|')) {
            let mut vars = json!({ "id": mailbox, "cursor": cursor, "count": 20, "folder": "INBOX", "newer_than_timestamp_ms": null });
            inbox_flags(&mut vars, &t);
            vars.as_object_mut().map(|o| o.remove("__relay_internal__pv__IGDIsProfessionalAccountGKrelayprovider"));
            return self.call(INBOX_PAGE, &vars);
        }
        let device = t.device_id.clone().ok_or("home page had no IGDMqttWebDeviceID")?;
        let mut vars = json!({ "device_id_for_iris_subscription": device });
        inbox_flags(&mut vars, &t);
        self.call(INBOX, &vars)
    }

    /// Frames of one person's story, in order, as posts (`pk`, `taken_at`, `user_id` are what the
    /// seen mutation takes). The web app asks for one reel per request
    /// (`variables:{media_id, reel_ids_arr:[user_id]}`); several ids at once is rejected.
    pub fn story_reel(&self, reel_id: &str) -> Result<Vec<Post>, String> {
        let v = self.story_reel_raw(reel_id)?;
        Ok(v["data"]["xdt_api__v1__feed__reels_media"]["reels_media"][0]["items"].as_array().into_iter().flatten().filter_map(parse_post).filter(|p| p.image.is_some()).collect())
    }

    pub fn story_reel_raw(&self, reel_id: &str) -> Result<Value, String> {
        let t = self.tokens()?;
        let vars = json!({
            "reel_ids_arr": [reel_id],
            "__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider": t.gate("19422"),
        });
        self.call(STORY_REEL, &vars)
    }

    pub fn likers_raw(&self, media_pk: &str) -> Result<Value, String> {
        self.call(LIKERS, &json!({ "media_id": media_pk, "show_story_rings": false }))
    }

    pub fn likers(&self, media_pk: &str) -> Result<Vec<UserRef>, String> {
        Ok(parse_user_list(&self.likers_raw(media_pk)?))
    }

    pub fn follow_list_raw(&self, user_pk: &str, followers: bool) -> Result<Value, String> {
        self.call(FOLLOW_LIST, &json!({ "isFollowerList": followers, "query": "", "userID": user_pk }))
    }

    /// The first page of someone's followers (`followers`) or of who they follow.
    pub fn follow_list(&self, user_pk: &str, followers: bool) -> Result<Vec<UserRef>, String> {
        Ok(parse_user_list(&self.follow_list_raw(user_pk, followers)?))
    }

    /// One page of someone's followers (`followers`) or of who they follow, narrowed to `query`
    /// when it isn't empty (the web's `/api/v1/friendships/{id}/followers|following/`).
    /// Falls back to the first page of the GraphQL list if that endpoint fails.
    /// The first few people you follow who follow `user_pk`, for "Followed by a, b + 3 more".
    pub fn mutual_followers(&self, user_pk: &str) -> Result<Vec<UserRef>, String> {
        if !user_pk.bytes().all(|b| b.is_ascii_digit()) {
            return Err("bad user id".into());
        }
        Ok(parse_follow_page(&self.rest_get(&format!("/api/v1/friendships/{user_pk}/mutual_followers/"))?).items)
    }

    pub fn follow_page(&self, user_pk: &str, followers: bool, query: &str, max_id: Option<&str>) -> Result<Page<UserRef>, String> {
        if !user_pk.bytes().all(|b| b.is_ascii_digit()) {
            return Err("bad user id".into());
        }
        let mut path = format!("/api/v1/friendships/{user_pk}/{}/?count=50&search_surface=follow_list_page", if followers { "followers" } else { "following" });
        let q = query.trim();
        if !q.is_empty() {
            path.push_str("&query=");
            path.push_str(&url_component(q));
        }
        if let Some(m) = max_id.filter(|m| !m.is_empty()) {
            path.push_str("&max_id=");
            path.push_str(&url_component(m));
        }
        match self.rest_get(&path) {
            Ok(v) => {
                let mut page = parse_follow_page(&v);
                self.fill_follow_state(&mut page.items);
                Ok(page)
            }
            Err(e) if max_id.is_none() => {
                eprintln!("[api] follow list: {e}; trying GraphQL");
                let v = self.call(FOLLOW_LIST, &json!({ "isFollowerList": followers, "query": q, "userID": user_pk }))?;
                Ok(Page { items: parse_user_list(&v), next_cursor: None })
            }
            Err(e) => Err(e),
        }
    }

    pub fn search_raw(&self, query: &str) -> Result<Value, String> {
        self.call(SEARCH, &json!({
            "data": { "context": "blended", "include_reel": "true", "query": query, "rank_token": "", "search_session_id": "", "search_surface": "web_top_search" },
            "hasQuery": true,
        }))
    }

    /// People, hashtags and places for a search-box query.
    pub fn search_all(&self, query: &str) -> Result<SearchResults, String> {
        Ok(parse_search_all(&self.search_raw(query)?))
    }

    /// Posts for a hashtag (`#tag`) or keyword, the web's search results grid.
    pub fn keyword_posts(&self, query: &str) -> Result<Vec<Post>, String> {
        let v = self.call(KEYWORD_POSTS, &json!({ "query": query, "first": 24, "search_session_id": "", "serp_session_id": "" }))?;
        Ok(edges(&v["data"]["xdt_fbsearch__top_serp_graphql"]).flat_map(|n| n["items"].as_array().cloned().unwrap_or_default()).filter_map(|m| parse_post(&m)).collect())
    }

    /// Top posts at a place.
    pub fn location_posts(&self, location_id: &str) -> Result<Vec<Post>, String> {
        let v = self.call(LOCATION_POSTS, &json!({ "location_id": location_id, "tab": "ranked", "first": 24, "page_size_override": 24 }))?;
        Ok(edges(&v["data"]["xdt_location_get_web_info_tab"]).filter_map(|n| parse_post(if n["media"].is_object() { &n["media"] } else { n })).collect())
    }

    /// One post or reel by media id (a shared post in DMs).
    pub fn media(&self, media_id: &str) -> Result<Post, String> {
        if media_id.is_empty() || !media_id.bytes().all(|b| b.is_ascii_digit() || b == b'_') {
            return Err("bad media id".into());
        }
        let r = recv(self.net.api_get(&format!("/api/v1/media/{media_id}/info/")))?;
        if r.status != 200 {
            return Err(format!("media info: HTTP {}", r.status));
        }
        let v: Value = serde_json::from_str(&r.body).map_err(|_| "media info: non-JSON body".to_owned())?;
        v["items"].get(0).and_then(parse_post).ok_or_else(|| "media info: no item".to_owned())
    }

    /// Posts someone is tagged in.
    pub fn tagged(&self, user_id: &str) -> Result<Vec<Post>, String> {
        self.tagged_page(user_id, None).map(|p| p.items)
    }

    /// A page of posts someone is tagged in, and the next page's cursor.
    pub fn tagged_page(&self, user_id: &str, after: Option<&str>) -> Result<Page<Post>, String> {
        let t = self.tokens()?;
        let mut vars = json!({ "user_id": user_id, "count": 12, "__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider": false, "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider": t.knob("14") });
        if let Some(c) = after {
            vars["after"] = c.into();
        }
        let v = self.call(TAGGED, &vars)?;
        let conn = &v["data"]["xdt_api__v1__usertags__user_id__feed_connection"];
        Ok(Page { items: edges(conn).filter_map(parse_post).collect(), next_cursor: cursor(conn) })
    }

    /// Someone's reposts, the page after `after` (raw).
    pub fn reposts_raw(&self, user_id: &str, after: Option<&str>) -> Result<Value, String> {
        // Without its relay-provider flags Instagram answers `missing_required_variable_value`.
        let t = self.tokens()?;
        let flags = |mut v: Value| {
            v["__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider"] = false.into();
            v["__relay_internal__pv__PolarisShortDramaEnabledrelayprovider"] = t.knob("14").into();
            v
        };
        match after {
            None => self.call(REPOSTS, &flags(json!({ "user_id": user_id }))),
            Some(c) => self.call(REPOSTS_MORE, &flags(json!({ "id": user_id, "max_id": c }))),
        }
    }

    /// A page of reposts and the next page's cursor (`None`: that's all of them).
    pub fn reposts_page(&self, user_id: &str, after: Option<&str>) -> Result<Page<Post>, String> {
        let v = self.reposts_raw(user_id, after)?;
        let tl = &v["data"]["fetch__XDTUserDict"]["user_reposts_timeline"];
        let next = tl["repost_next_max_id"].as_str().filter(|c| !c.is_empty() && tl["repost_more_available"].as_bool() != Some(false)).map(str::to_owned);
        Ok(Page { items: media_list(&v["data"]), next_cursor: next })
    }

    /// Someone's reposts grid.
    pub fn reposts(&self, user_id: &str) -> Result<Vec<Post>, String> {
        let v = self.reposts_raw(user_id, None)?;
        let posts = media_list(&v["data"]);
        if posts.is_empty() {
            let keys: Vec<&String> = v["data"].as_object().map(|o| o.keys().collect()).unwrap_or_default();
            eprintln!("[api] reposts: no media found under data {keys:?}");
        }
        Ok(posts)
    }

    /// Upload a photo, video or voice clip for DMs (`FileMercuryUploadService`). Returns the
    /// attachment id `MEDIA_SEND` takes. Nothing is sent to anyone by this step.
    /// `voice`: (waveform amplitudes 0..1, samples per second) marks it a voice clip.
    pub fn upload_attachment(&self, bytes: &[u8], filename: &str, mime: &str, voice: Option<(Vec<f32>, f32)>) -> Result<String, String> {
        if bytes.is_empty() || bytes.len() > 25 * 1024 * 1024 {
            return Err("file is empty or over 25 MB".into());
        }
        let t = self.tokens()?;
        let mut fields = json!({ "fb_dtsg": t.fb_dtsg, "lsd": t.lsd, "jazoest": t.jazoest(), "__a": "1", "__d": "www", "__user": "0", "__comet_req": "7" });
        if let Some((amps, freq)) = &voice {
            fields["voice_clip"] = "true".into();
            fields["voice_clip_waveform_data"] = json!({ "amplitudes": amps, "sampling_freq": freq.round() as i64 }).to_string().into();
        }
        let spec = json!({ "fields": fields, "files": [{ "name": "upload_1024", "filename": filename, "type": mime, "b64": crate::base64(bytes) }] });
        let body = format!("\u{1}LUMEN-MULTIPART\u{1}{spec}");
        let r = recv(self.net.request(crate::Method::Post, "/ajax/mercury/upload.php", Some(body), &[("x-ig-app-id", crate::IG_APP_ID), ("x-fb-lsd", t.lsd.as_str()), ("x-asbd-id", "359341")]))?;
        if r.status != 200 {
            return Err(format!("upload: HTTP {}", r.status));
        }
        parse_upload(&r.body)
    }

    /// Send an uploaded attachment into a chat.
    pub fn send_attachment(&self, thread_fbid: &str, attachment_fbid: &str, reply_to_message: Option<&str>) -> Result<String, String> {
        let vars = json!({
            "attachment_fbid": attachment_fbid, "forwarded_from_thread_id": null, "is_forwarded_from_own_message": null,
            "offline_threading_id": offline_threading_id(), "reply_to_message_id": reply_to_message, "thread_id": thread_fbid,
        });
        let v = self.mutate(MEDIA_SEND, &vars, "xig_direct_media_send_with_slide_messaging_response")?;
        Ok(s(&v["data"]["xig_direct_media_send_with_slide_messaging_response"]["message_id"]))
    }

    /// GIFs (or stickers) matching `query`.
    pub fn gifs(&self, query: &str, stickers: bool) -> Result<Vec<Gif>, String> {
        Ok(parse_gifs(&self.call(if stickers { STICKERS } else { GIFS }, &json!({ "search_query": query }))?))
    }

    /// Send a GIF or sticker (by search result id) into a chat.
    pub fn send_gif(&self, thread_fbid: &str, gif_id: &str, sticker: bool) -> Result<(), String> {
        let otid = offline_threading_id();
        let vars = json!({
            "data": { "is_random": false, "is_sticker": sticker, "reply_to_message_id": null, "sticker_id": gif_id },
            "send_data": { "forwarded_from_thread_id": null, "is_forwarded_from_own_message": null, "offline_threading_id": otid, "recipient_users": null, "reply_to_message_id": null, "send_attribution": null, "thread_id": thread_fbid },
        });
        self.call(ANIMATED_SEND, &vars).map(drop)
    }

    /// The Reels tab: a page of reels, then more from `after`.
    pub fn reels(&self, after: Option<&str>) -> Result<Page<Post>, String> {
        let mut vars = json!({ "data": { "container_module": "clips_tab_desktop_page" }, "first": 10 });
        if let Some(a) = after {
            vars["after"] = a.into();
        }
        for k in ["PolarisProductTagIndicatorEnabled", "PolarisReelsRecoDebugOverlayEnabled", "PolarisShortDramaEnabled", "PolarisThreadsStyleCommentsEnabled"] {
            vars[format!("__relay_internal__pv__{k}relayprovider")] = false.into();
        }
        let v = self.call(REELS, &vars)?;
        let conn = &v["data"]["xdt_api__v1__clips__home__connection_v2"];
        Ok(Page { items: edges(conn).filter_map(|n| parse_post(&n["media"])).collect(), next_cursor: cursor(conn) })
    }

    /// The Explore grid (`/api/v1/discover/web/explore_grid/`).
    pub fn explore(&self, max_id: Option<&str>) -> Result<Page<Post>, String> {
        // The web's own `discover/web/explore_grid` answers 404 now; topical_explore has the same
        // sectional grid and paging.
        const BASE: &str = "/api/v1/discover/topical_explore/?is_prefetch=false&omit_cover_media=true&module=explore_popular&use_sectional_payload=true&cluster_id=explore_all%3A0&include_fixed_destinations=true";
        let path = match max_id {
            Some(m) if m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') => format!("{BASE}&max_id={m}"),
            _ => BASE.to_owned(),
        };
        let v = self.rest_get(&path)?;
        Ok(Page { items: collect_media(&v["sectional_items"]), next_cursor: v["next_max_id"].as_str().map(str::to_owned).filter(|_| v["more_available"].as_bool() == Some(true)) })
    }

    /// Your saved posts (all of them, or one collection).
    pub fn saved(&self, collection: Option<&str>) -> Result<Vec<Post>, String> {
        let path = match collection {
            Some(id) if id.bytes().all(|b| b.is_ascii_digit()) => format!("/api/v1/feed/collection/{id}/posts/"),
            Some(_) => return Err("bad collection id".into()),
            None => "/api/v1/feed/saved/posts/".to_owned(),
        };
        Ok(collect_media(&self.rest_get(&path)?["items"]))
    }

    /// Your saved collections: (id, name, cover image).
    pub fn collections(&self) -> Result<Vec<(String, String, Option<Image>)>, String> {
        let v = self.call(COLLECTIONS, &json!({ "first": 50 }))?;
        Ok(edges(&v["data"]["viewer"]["media_collections"])
            .filter_map(|n| {
                let id = n["collection_id"].as_str().map(str::to_owned).or_else(|| n["collection_id"].as_i64().map(|i| i.to_string())).or_else(|| n["id"].as_str().map(str::to_owned))?;
                let cover = n["cover_media"].as_object().and_then(|_| best_image(&n["cover_media"])).or_else(|| n["cover_media_list"].get(0).and_then(best_image));
                Some((id, s(&n["collection_name"]), cover))
            })
            .collect())
    }

    /// Edit-profile form values (`form_data`): name, username, bio, website, email, phone, gender.
    pub fn profile_form(&self) -> Result<Value, String> {
        Ok(self.rest_get("/api/v1/accounts/edit/web_form_data/")?["form_data"].clone())
    }

    /// Save the edit-profile form (the web's `/api/v1/web/accounts/edit/`).
    pub fn save_profile(&self, form: &[(&str, &str)]) -> Result<(), String> {
        let enc = |v: &str| v.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        let body = form.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&");
        let r = recv(self.net.request(crate::Method::Post, "/api/v1/web/accounts/edit/", Some(body), &[("x-ig-app-id", crate::IG_APP_ID), ("content-type", "application/x-www-form-urlencoded")]))?;
        let v: Value = serde_json::from_str(&r.body).unwrap_or(Value::Null);
        if r.status == 200 && v["status"] == "ok" {
            Ok(())
        } else {
            Err(v["message"].as_str().map(str::to_owned).unwrap_or_else(|| format!("HTTP {}", r.status)))
        }
    }

    pub fn pin_thread(&self, thread_fbid: &str, on: bool) -> Result<(), String> {
        self.call(if on { PIN_THREAD } else { UNPIN_THREAD }, &json!({ "pin": on, "thread_fbid": thread_fbid })).map(drop)
    }

    /// Mute a chat's notifications (forever), or unmute.
    pub fn mute_thread(&self, thread_fbid: &str, on: bool) -> Result<(), String> {
        self.call(MUTE_THREAD, &json!({ "mute_seconds": if on { -1 } else { 0 }, "offline_threading_id": offline_threading_id(), "thread_fbid": thread_fbid })).map(drop)
    }

    /// Delete a chat (for you).
    pub fn delete_thread(&self, thread_fbid: &str) -> Result<(), String> {
        self.call(DELETE_THREAD, &json!({ "should_move_future_requests_to_spam": false, "thread_fbid": thread_fbid })).map(drop)
    }

    pub fn edit_message(&self, thread_fbid: &str, message_id: &str, text: &str) -> Result<(), String> {
        let vars = json!({ "body": text, "offline_threading_id": offline_threading_id(), "target_item_id": null, "target_message_id": message_id, "thread_id": thread_fbid });
        self.call(EDIT_MESSAGE, &vars).map(drop)
    }

    /// Unsend one of your messages (the app API's item delete).
    pub fn unsend(&self, thread_id: &str, item_id: &str) -> Result<(), String> {
        let ok = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-$".contains(&b));
        if !ok(thread_id) || !ok(item_id) {
            return Err("bad thread or message id".into());
        }
        let enc: String = item_id.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let r = recv(self.net.request(crate::Method::Post, &format!("/api/v1/direct_v2/threads/{thread_id}/items/{enc}/delete/"), Some(String::new()), &[("x-ig-app-id", crate::IG_APP_ID), ("content-type", "application/x-www-form-urlencoded")]))?;
        let v: Value = serde_json::from_str(&r.body).unwrap_or(Value::Null);
        if r.status == 200 && v["status"] == "ok" { Ok(()) } else { Err(v["message"].as_str().map(str::to_owned).unwrap_or_else(|| format!("HTTP {}", r.status))) }
    }

    /// Forward a photo / video from one chat to another.
    pub fn forward_media(&self, to_thread_fbid: &str, attachment_fbid: &str, from_thread_fbid: &str) -> Result<(), String> {
        let vars = json!({
            "attachment_fbid": attachment_fbid, "forwarded_from_thread_id": from_thread_fbid, "forwarded_from_thread_item_id": null,
            "is_forwarded_from_own_message": null, "offline_threading_id": offline_threading_id(), "recipient_users": null, "thread_id": to_thread_fbid,
        });
        self.call(FORWARD_MEDIA, &vars).map(drop)
    }

    /// People asking to follow you (private accounts).
    pub fn follow_requests(&self) -> Result<Vec<UserRef>, String> {
        Ok(parse_follow_page(&self.rest_get("/api/v1/friendships/pending/")?).items)
    }

    /// Confirm (`approve`) or delete a follow request, as the web's request list does.
    pub fn answer_follow_request(&self, user_pk: &str, approve: bool) -> Result<(), String> {
        if !user_pk.bytes().all(|b| b.is_ascii_digit()) {
            return Err("bad user id".into());
        }
        let path = format!("/api/v1/web/friendships/{user_pk}/{}/", if approve { "approve" } else { "ignore" });
        let r = recv(self.net.request(crate::Method::Post, &path, Some(String::new()), &[("x-ig-app-id", crate::IG_APP_ID), ("content-type", "application/x-www-form-urlencoded")]))?;
        if r.status == 200 { Ok(()) } else { Err(format!("{path}: HTTP {}", r.status)) }
    }

    /// The friendships list endpoints leave out whether you follow each person; the web asks
    /// `friendships/show_many` for that. Best effort: on failure the state stays unknown.
    fn fill_follow_state(&self, users: &mut [UserRef]) {
        let ids: Vec<&str> = users.iter().filter(|u| u.you_follow.is_none() && u.pk.bytes().all(|b| b.is_ascii_digit())).map(|u| u.pk.as_str()).collect();
        if ids.is_empty() {
            return;
        }
        let body = format!("user_ids={}", ids.join("%2C"));
        let res = recv(self.net.request(crate::Method::Post, "/api/v1/friendships/show_many/", Some(body), &[("x-ig-app-id", crate::IG_APP_ID), ("content-type", "application/x-www-form-urlencoded")]));
        let Some(v) = res.ok().filter(|r| r.status == 200).and_then(|r| serde_json::from_str::<Value>(&r.body).ok()) else {
            return eprintln!("[api] show_many failed");
        };
        for u in users.iter_mut().filter(|u| u.you_follow.is_none()) {
            u.you_follow = v["friendship_statuses"][&u.pk]["following"].as_bool();
        }
    }

    fn rest_post(&self, path: &str, form: String) -> Result<Value, String> {
        let r = recv(self.net.request(crate::Method::Post, path, Some(form), &[("x-ig-app-id", crate::IG_APP_ID), ("content-type", "application/x-www-form-urlencoded")]))?;
        if r.status != 200 {
            return Err(format!("{path}: HTTP {}", r.status));
        }
        serde_json::from_str(&r.body).map_err(|_| format!("{path}: non-JSON body"))
    }

    /// Your stories archive, a page of days (`/api/v1/archive/reel/day_shells/`, as the web app asks).
    pub fn story_archive_raw(&self, max_id: Option<&str>) -> Result<Value, String> {
        let tz = crate::local_utc_offset();
        let path = match max_id {
            Some(m) => format!("/api/v1/archive/reel/day_shells/?timezone_offset={tz}&max_id={}", m.replace(['&', '?', '#'], "")),
            None => format!("/api/v1/archive/reel/day_shells/?timezone_offset={tz}"),
        };
        self.comet_get(&path)
    }

    /// GET like the web's `cometAsyncFetch`: session tokens ride in the query and the answer is
    /// `for (;;);`-guarded. Some endpoints answer the plain `apiGet` form with an empty body.
    fn comet_get(&self, path: &str) -> Result<Value, String> {
        self.comet_post(path, &[])
    }

    /// `comet_get` with more form fields (a Bloks app's `params`).
    fn comet_post(&self, path: &str, extra: &[(&str, &str)]) -> Result<Value, String> {
        let t = self.tokens()?;
        let jazoest = t.jazoest();
        let mut fields = vec![("__a", "1"), ("__comet_req", "7"), ("__user", "0"), ("fb_dtsg", t.fb_dtsg.as_str()), ("jazoest", jazoest.as_str()), ("lsd", t.lsd.as_str())];
        fields.extend_from_slice(extra);
        let q = form(&fields);
        let r = recv(self.net.request(crate::Method::Post, path, Some(q), &[("x-ig-app-id", crate::IG_APP_ID), ("x-fb-lsd", t.lsd.as_str()), ("x-asbd-id", ASBD_ID), ("content-type", "application/x-www-form-urlencoded")]))?;
        if r.status != 200 {
            return Err(format!("{path}: HTTP {}", r.status));
        }
        let v: Value = serde_json::from_str(r.body.trim_start().trim_start_matches("for (;;);"))
            .map_err(|_| format!("{path}: non-JSON body starting {:?}", r.body.chars().take(40).collect::<String>()))?;
        // Comet wraps the answer in `payload`.
        Ok(if v["payload"].is_object() { v["payload"].clone() } else { v })
    }

    /// A "Your activity" web Bloks screen (`liked_media_screen`, `comments_screen`): its first page.
    pub fn activity_screen_raw(&self, screen: &str) -> Result<Value, String> {
        let bkv = self.tokens()?.bloks_version().ok_or("no Bloks version on the home page")?;
        self.comet_post(&format!("/async/wbloks/fetch/?appid=com.instagram.privacy.activity_center.{screen}&type=app&__bkv={bkv}"), &[("params", "{}")])
    }

    /// Posts you liked, newest first: Instagram's "Your activity → Likes".
    pub fn liked_raw(&self) -> Result<Value, String> {
        self.activity_screen_raw("liked_media_screen")
    }

    /// Your liked posts, newest first (the first page Instagram's Likes screen shows), as thin posts:
    /// id, shortcode and a 240 px thumbnail. Opening one loads the rest.
    pub fn liked(&self) -> Result<Vec<Post>, String> {
        let v = self.liked_raw()?;
        let mut out = Vec::new();
        strings(&v, &mut |s| out.extend(parse_liked_bloks(s)));
        let mut seen = std::collections::HashSet::new();
        out.retain(|p: &Post| seen.insert(p.id.clone()));
        Ok(out)
    }

    /// Your comments, newest first (the first page of Instagram's "Your activity → Comments").
    pub fn my_comments(&self) -> Result<Vec<MyComment>, String> {
        let v = self.activity_screen_raw("comments_screen")?;
        let mut out = Vec::new();
        strings(&v, &mut |s| out.extend(parse_comments_bloks(s)));
        let mut seen = std::collections::HashSet::new();
        out.retain(|c: &MyComment| seen.insert((c.post.id.clone(), c.text.clone(), c.ago.clone())));
        Ok(out)
    }

    /// Every archived story day's reel id (`archiveDay:…`), newest first, at most `limit`.
    pub fn story_archive_days(&self, limit: usize) -> Result<Vec<String>, String> {
        let (mut days, mut max_id) = (Vec::new(), None::<String>);
        loop {
            let v = self.story_archive_raw(max_id.as_deref())?;
            days.extend(v["items"].as_array().into_iter().flatten().filter_map(|d| d["id"].as_str().map(str::to_owned)));
            max_id = v["max_id"].as_str().filter(|m| !m.is_empty()).map(str::to_owned).or_else(|| v["max_id"].as_i64().map(|n| n.to_string()));
            if days.len() >= limit || max_id.is_none() || v["more_available"].as_bool() != Some(true) {
                days.truncate(limit);
                return Ok(days);
            }
        }
    }

    /// New highlight from your stories; `media_ids` are `Post::id`s (`{pk}_{user}`), the first is the cover.
    pub fn create_highlight(&self, title: &str, media_ids: &[String]) -> Result<(), String> {
        let Some(cover) = media_ids.first() else { return Err("no stories picked".into()) };
        let body = form(&[
            ("cover", &json!({ "media_id": cover }).to_string()),
            ("media_ids", &json!(media_ids).to_string()),
            ("source", "self_profile"),
            ("title", title),
        ]);
        let v = self.rest_post("/api/v1/highlights/create_reel/", body)?;
        if v["status"] == "ok" { Ok(()) } else { Err(v["message"].as_str().unwrap_or("Instagram said no").to_owned()) }
    }

    fn rest_get(&self, path: &str) -> Result<Value, String> {
        let r = recv(self.net.api_get(path))?;
        if r.status != 200 {
            return Err(format!("{path}: HTTP {}", r.status));
        }
        serde_json::from_str(&r.body).map_err(|_| format!("{path}: non-JSON body"))
    }

    pub fn set_repost(&self, media_pk: &str, on: bool) -> Result<(), String> {
        let input = if on { json!({ "audience": 7, "media_id": media_pk, "note_style": 13, "text": "" }) } else { json!({ "media_id": media_pk }) };
        self.call(if on { REPOST } else { UNREPOST }, &json!({ "input": input })).map(drop)
    }

    /// Send a post into a chat (by thread), or to a person with no chat yet.
    pub fn share_media(&self, media_pk: &str, thread_fbid: Option<&str>, recipient: &str) -> Result<(), String> {
        let vars = json!({
            "data": { "media_id": media_pk },
            "send_data": {
                "forwarded_from_thread_id": null, "is_forwarded_from_own_message": null, "offline_threading_id": offline_threading_id(),
                "recipient_users": if thread_fbid.is_some() { Value::Null } else { json!([recipient]).to_string().into() },
                "thread_id": thread_fbid,
            },
        });
        self.call(MEDIA_SHARE, &vars).map(drop)
    }

    pub fn set_comment_like(&self, comment_id: &str, on: bool) -> Result<(), String> {
        self.call(if on { COMMENT_LIKE } else { COMMENT_UNLIKE }, &json!({ "input": { "comment_id": comment_id } })).map(drop)
    }

    pub fn delete_comment(&self, media_pk: &str, comment_id: &str) -> Result<(), String> {
        self.call(COMMENT_DELETE, &json!({ "input": { "comment_id": comment_id, "media_id": media_pk } })).map(drop)
    }

    pub fn set_story_like(&self, media_pk: &str, on: bool) -> Result<(), String> {
        // A refused like answers with a null root, not an error: check it so the heart reverts.
        let vars = json!({ "input": { "media_id": media_pk } });
        if on { self.mutate(STORY_LIKE, &vars, "xig_send_story_like") } else { self.mutate(STORY_UNLIKE, &vars, "xig_unsend_story_like") }.map(drop)
    }

    /// Reply to a story frame in DMs: into your thread with them, or to them by user id.
    pub fn story_reply(&self, media_pk: &str, reel_id: &str, text: &str, thread_fbid: Option<&str>, recipient: &str) -> Result<(), String> {
        let otid = offline_threading_id();
        let vars = json!({
            "data": { "is_shh_mode": false, "media_id": media_pk, "reaction_emoji": null, "reel_id": reel_id, "sampled": false, "share_client_context": otid, "text": { "sensitive_string_value": text } },
            "send_data": {
                "forwarded_from_thread_id": null, "is_forwarded_from_own_message": null, "offline_threading_id": otid,
                "recipient_users": if thread_fbid.is_some() { Value::Null } else { json!([recipient]).to_string().into() },
                "thread_id": thread_fbid,
            },
        });
        self.mutate(STORY_REPLY, &vars, "direct_story_share_reply_with_slide_message_response").map(drop)
    }

    /// The "Requests" folder, and its "Hidden requests" (Instagram's SPAM folder, same answer).
    pub fn requests(&self) -> Result<(Page<InboxThread>, Page<InboxThread>), String> {
        let t = self.tokens()?;
        let device = t.device_id.clone().ok_or("home page had no IGDMqttWebDeviceID")?;
        let mut vars = json!({ "device_id_for_iris_subscription": device });
        inbox_flags(&mut vars, &t);
        // A timestamp, not a flag: requests from the last 30 days.
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        vars["__relay_internal__pv__IGD30DayAgoTimestampMsrelayprovider"] = (now_ms - 30 * 24 * 3600 * 1000).into();
        let v = self.call(REQUESTS, &vars)?;
        Ok((parse_inbox(&v), parse_mailbox(&v["data"]["spamMailbox"])))
    }

    pub fn accept_request(&self, thread_fbid: &str) -> Result<(), String> {
        self.call(ACCEPT_REQUEST, &json!({ "ig_inbox_folder": "PENDING", "offline_threading_id": offline_threading_id(), "thread_fbid": thread_fbid })).map(drop)
    }

    /// People matching a search-box query, best first (hashtags and places dropped).
    pub fn search_users(&self, query: &str) -> Result<Vec<UserRef>, String> {
        Ok(parse_search(&self.search_raw(query)?))
    }

    /// A mutation whose response must carry `data.<root>`; a null root means Instagram refused it.
    fn mutate(&self, op: Op, variables: &Value, root: &str) -> Result<Value, String> {
        let v = self.call(op, variables)?;
        if v["data"][root].is_null() {
            return Err(format!("{}: empty response", op.0));
        }
        Ok(v)
    }

    pub fn set_like(&self, media_pk: &str, on: bool) -> Result<(), String> {
        if on {
            self.mutate(LIKE, &json!({ "include_hidden_likes_string_variant": false, "input": { "container_module": "feed_timeline", "media_id": media_pk, "tracking_token": null } }), "xig_media_like")
        } else {
            self.mutate(UNLIKE, &json!({ "include_hidden_likes_string_variant": false, "input": { "media_id": media_pk, "tracking_token": null } }), "xig_media_unlike")
        }
        .map(drop)
    }

    pub fn set_saved(&self, media_pk: &str, on: bool) -> Result<(), String> {
        if on {
            self.mutate(SAVE, &json!({ "input": { "container_module": "feed_timeline", "inventory_source": null, "logging_info_token": null, "media_id": media_pk, "nav_chain": null } }), "xig_media_save")
        } else {
            self.mutate(UNSAVE, &json!({ "input": { "media_id": media_pk } }), "xig_media_unsave")
        }
        .map(drop)
    }

    /// Post a top-level comment; returns it as Instagram stored it.
    /// Comment on a post, or (`reply_to`: a comment id) reply under a comment.
    pub fn add_comment(&self, media_pk: &str, text: &str, reply_to: Option<&str>) -> Result<Comment, String> {
        let v = self.mutate(COMMENT, &json!({ "data": { "comment_text": text, "media_id": media_pk, "replied_to_comment_fbid": reply_to, "tracking_token": null }, "root_connections": [] }), "xig_comment_create")?;
        parse_created_comment(&v).ok_or_else(|| "comment create: no comment in the response".to_owned())
    }

    /// Follow / unfollow (unfollowing also cancels a pending request). `Ok(true)`: the account is
    /// private and a follow request is now pending instead.
    pub fn set_follow(&self, user_pk: &str, on: bool) -> Result<bool, String> {
        let (op, root) = if on { (FOLLOW, "xdt_create_friendship") } else { (UNFOLLOW, "xdt_destroy_friendship") };
        let v = self.mutate(op, &json!({ "target_user_id": user_pk }), root)?;
        Ok(on && follow_requested(&v["data"][root]))
    }

    /// Send a text DM into an existing thread (`thread_fbid` = `InboxThread::id`); returns the new message id.
    pub fn send_text(&self, thread_fbid: &str, text: &str) -> Result<String, String> {
        self.send_text_to(Some(thread_fbid), &[], text, None)
    }

    /// Send into a thread, or (no thread yet: a new chat) to people by user id; Instagram creates
    /// the thread on the first message.
    pub fn send_text_to(&self, thread_fbid: Option<&str>, recipients: &[&str], text: &str, reply_to_message: Option<&str>) -> Result<String, String> {
        if thread_fbid.is_none() && (recipients.is_empty() || recipients.iter().any(|r| r.is_empty() || !r.bytes().all(|b| b.is_ascii_digit()))) {
            return Err("no thread or valid recipients".into());
        }
        let vars = json!({
            "commands": null, "forwarded_from_thread_id": null, "ig_thread_igid": thread_fbid, "is_forwarded_from_own_message": null,
            "mentioned_user_ids": null, "mentions": null, "offline_threading_id": offline_threading_id(), "recipient_igids": if thread_fbid.is_some() { Value::Null } else { json!(recipients) },
            "replied_to_item_id": null, "reply_to_message_id": reply_to_message, "send_attribution": null, "text": { "sensitive_string_value": text },
        });
        let v = self.mutate(SEND_TEXT, &vars, "xig_direct_text_send_with_slide_messaging_response")?;
        Ok(s(&v["data"]["xig_direct_text_send_with_slide_messaging_response"]["message_id"]))
    }

    /// Add (`on`) or remove your emoji reaction on a message (`DirectMessage::id`).
    pub fn react(&self, thread_fbid: &str, message_id: &str, emoji: &str, on: bool) -> Result<(), String> {
        let input = json!({ "emoji": emoji, "item_id": "", "message_id": message_id, "reaction_status": if on { "created" } else { "deleted" }, "thread_id": thread_fbid });
        self.mutate(REACT, &json!({ "input": input }), "xig_direct_reaction_send_with_slide_messaging_response").map(drop)
    }

    /// Mark a thread read up to `message_id` (its newest message). `thread_id` comes from [`parse_thread_ids`].
    pub fn mark_thread_read(&self, thread_id: &str, message_id: &str) -> Result<(), String> {
        let vars = json!({ "data": { "item_id": "", "message_id": message_id }, "metadata": { "ig_thread_igid": thread_id } });
        self.mutate(MARK_READ, &vars, "xig_direct_item_seen_mutation_with_slide_messaging_response").map(drop)
    }

    /// Tell Instagram you viewed one story frame (a `story_reel` item).
    pub fn mark_story_seen(&self, reel_id: &str, frame: &Post) -> Result<(), String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let vars = json!({ "reelId": reel_id, "reelMediaId": frame.pk, "reelMediaOwnerId": frame.user_id, "reelMediaTakenAt": frame.taken_at, "viewSeenAt": now });
        self.mutate(STORY_SEEN, &vars, "xdt_mark_story_reel_seen").map(drop)
    }

    /// A person's current note, if they have one (text, or "♫ title · artist" for a music note).
    pub fn note(&self, user_id: &str) -> Result<Option<String>, String> {
        Ok(parse_note(&self.call(NOTE, &json!({ "user_id": user_id }))?))
    }

    /// Like `note`, plus a music note's 30 s preview file.
    pub fn note_with_audio(&self, user_id: &str) -> Result<Option<(String, Option<String>)>, String> {
        let v = self.call(NOTE, &json!({ "user_id": user_id }))?;
        Ok(parse_note(&v).map(|text| (text, parse_note_audio(&v))))
    }

    /// Search songs for a note; `browse_session` is one id per composer opening.
    pub fn search_music(&self, query: &str, browse_session: &str) -> Result<(String, Vec<Track>), String> {
        let v = self.call(NOTES_MUSIC_SEARCH, &json!({ "params": { "browse_session_id": browse_session, "product": "music_notes", "q": query } }))?;
        Ok(parse_music_search(&v))
    }

    /// Post a note with a song (replaces your current one).
    pub fn create_music_note(&self, text: &str, track: &Track, alacorn_session: &str, browse_session: &str) -> Result<(), String> {
        let v = self.call(CREATE_NOTE, &note_vars(text, Some((track, alacorn_session, browse_session))))?;
        if v["data"]["xdt_create_inbox_tray_item"]["inbox_tray_item"].is_null() {
            return Err("Instagram didn't share the note".into());
        }
        Ok(())
    }

    /// Post a text note (replaces your current one), shared with followers you follow back.
    pub fn create_note(&self, text: &str) -> Result<(), String> {
        self.rest_post("/api/v1/notes/create_note/", format!("note_style=0&audience=0&text={}", url_component(text))).map(drop)
    }

    /// Delete your current note (`my_pk`: your user id), if you have one.
    pub fn delete_my_note(&self, my_pk: &str) -> Result<(), String> {
        let v = self.call(NOTE, &json!({ "user_id": my_pk }))?;
        let id = v["data"]["xdt_get_inbox_tray_items"]["inbox_tray_items"].as_array().into_iter().flatten().map(|i| s(&i["note_dict"]["id"])).find(|id| !id.is_empty()).ok_or("no note to delete")?;
        self.rest_post("/api/v1/notes/delete_note/", format!("id={}", url_component(&id))).map(drop)
    }

    /// The notes tray: (author, note, music preview), in Instagram's order.
    pub fn notes_tray(&self) -> Result<Vec<(UserRef, String, Option<String>)>, String> {
        Ok(parse_notes_tray(&self.call(INBOX_TRAY, &json!({}))?))
    }

    /// The newest messages of a chat (one page).
    pub fn messages(&self, thread_id: &str) -> Result<Vec<DirectMessage>, String> {
        Ok(self.messages_page(thread_id, None)?.0)
    }

    /// One page of a chat, newest first: the newest page (`after` = `None`), or the page older than
    /// a cursor this returned. The page size is Instagram's own (20), whatever `first` says.
    pub fn messages_page(&self, thread_id: &str, after: Option<&str>) -> Result<(Vec<DirectMessage>, Option<String>), String> {
        let Some(a) = after else {
            // The newest page, exactly as the website asks for it (captured from instagram.com).
            let vars = json!({
                "min_uq_seq_id": null,
                "thread_fbid": thread_id,
                "__relay_internal__pv__IGDEnableOffMsysChatThemesQErelayprovider": false,
                "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20,
                "__relay_internal__pv__IGDStoryReplyGroupingEnabledrelayprovider": false,
                "__relay_internal__pv__IGDHideSeenWhenReadReceiptsOffGKrelayprovider": false,
                "__relay_internal__pv__IGDSafetyNoticesWebEnabledrelayprovider": true,
            });
            return Ok(parse_messages_page(&self.call(THREAD_DETAIL, &vars)?));
        };
        let vars = json!({ "id": thread_id, "first": 20, "after": a, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 });
        let v = self.call(THREAD_MESSAGES, &vars)?;
        Ok(parse_messages_page(&v))
    }

    pub fn my_posts(&self, after: Option<&str>) -> Result<Page<Post>, String> {
        let username = self.tokens()?.username.ok_or("home page had no viewer username")?;
        self.user_posts(&username, after)
    }

    pub fn profile_raw(&self, user_id: &str) -> Result<Value, String> {
        let t = self.tokens()?;
        let mut vars = json!({ "enable_integrity_filters": true, "id": user_id });
        for (k, on) in [
            ("PolarisCASB976ProfileEnabled", t.gate("17028")),
            ("PolarisCannesGuardianExperienceEnabled", t.gate("6793")),
            ("PolarisDSA16EntrypointEnabled", t.gate("4622")),
            ("PolarisProfileInformTreatmentBannerEnabled", t.knob("6481")),
            ("PolarisProfileRingsGradientEnabled", t.gate("25273")),
            ("PolarisRepostsConsumptionEnabled", t.gate("9448")),
            ("PolarisShortDramaEnabled", t.knob("14")),
            ("PolarisWebSchoolsEnabled", t.gate("17363")),
        ] {
            vars[format!("__relay_internal__pv__{k}relayprovider")] = on.into();
        }
        self.call(PROFILE, &vars)
    }

    pub fn profile(&self, user_id: &str) -> Result<Profile, String> {
        let v = self.profile_raw(user_id)?;
        parse_profile(&v).ok_or_else(|| "profile response had no user".to_owned())
    }

    pub fn highlights_raw(&self, user_id: &str) -> Result<Value, String> {
        self.call(HIGHLIGHTS, &json!({ "user_id": user_id }))
    }

    pub fn highlights(&self, user_id: &str) -> Result<Vec<Highlight>, String> {
        Ok(parse_highlights(&self.highlights_raw(user_id)?))
    }

    /// Frames of one highlight (`Highlight::id`).
    pub fn highlight_frames(&self, highlight_id: &str) -> Result<Vec<Post>, String> {
        let t = self.tokens()?;
        let vars = json!({
            "reel_ids_arr": [highlight_id],
            "media_id": null,
            "is_highlight": true,
            "__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider": t.gate("19422"),
        });
        let v = self.call(STORY_REEL, &vars)?;
        Ok(v["data"]["xdt_api__v1__feed__reels_media"]["reels_media"][0]["items"].as_array().into_iter().flatten().filter_map(parse_post).filter(|p| p.image.is_some()).collect())
    }

    /// Anyone's posts grid (newest first).
    pub fn user_posts(&self, username: &str, after: Option<&str>) -> Result<Page<Post>, String> {
        let t = self.tokens()?;
        let mut vars = json!({
            "data": { "count": 12, "include_reel_media_seen_timestamp": true, "include_relationship_info": true, "latest_besties_reel_media": true, "latest_reel_media": true },
            "username": username,
        });
        if let Some(c) = after {
            vars["after"] = c.into();
        }
        profile_flags(&mut vars, &t);
        let v = self.call(PROFILE_POSTS, &vars)?;
        let conn = &v["data"]["xdt_api__v1__feed__user_timeline_graphql_connection"];
        Ok(Page { items: edges(conn).filter_map(|n| parse_post(n)).collect(), next_cursor: cursor(conn) })
    }
}

fn recv(rx: std::sync::mpsc::Receiver<Result<crate::Response, String>>) -> Result<crate::Response, String> {
    let r = rx.recv().map_err(|_| "network thread is gone".to_owned())?;
    if let Ok(r) = &r {
        crate::health::note(r.status, &r.body);
    }
    r
}

fn edges(conn: &Value) -> impl Iterator<Item = &Value> {
    conn["edges"].as_array().into_iter().flatten().map(|e| &e["node"])
}

fn cursor(conn: &Value) -> Option<String> {
    conn["page_info"]["has_next_page"].as_bool().filter(|&more| more).and(conn["page_info"]["end_cursor"].as_str().map(str::to_owned))
}

fn s(v: &Value) -> String {
    v.as_str().map(str::to_owned).or_else(|| v.as_i64().map(|n| n.to_string())).unwrap_or_default()
}

pub fn parse_feed(v: &Value) -> Page<Post> {
    let conn = &v["data"]["xdt_api__v1__feed__timeline__connection"];
    // Posts are `media` nodes; suggested posts come as `explore_story.media` (ads carry `ad` and are skipped).
    let post = |n: &Value| parse_post(&n["media"]).or_else(|| n["explore_story"]["ad"].is_null().then(|| parse_post(&n["explore_story"]["media"])).flatten());
    Page { items: edges(conn).filter_map(|n| post(&n)).collect(), next_cursor: cursor(conn) }
}

fn best_image(m: &Value) -> Option<Image> {
    let all: Vec<(u32, u32, String)> = m["image_versions2"]["candidates"]
        .as_array()?
        .iter()
        .filter_map(|c| Some((c["width"].as_u64()? as u32, c["height"].as_u64()? as u32, c["url"].as_str()?.to_owned())))
        .collect();
    // Equal widths: the taller one is the uncropped original (a square crop is also listed).
    let (width, height, url) = all.iter().max_by_key(|(w, h, _)| (*w, *h))?.clone();
    let ratio = width as f32 / height.max(1) as f32;
    let mut smaller: Vec<(u32, u32, String)> = all
        .into_iter()
        .filter(|(w, h, _)| *w < width && (*w as f32 / (*h).max(1) as f32 / ratio - 1.).abs() < 0.03)
        .collect();
    smaller.sort_by_key(|(w, _, _)| *w);
    smaller.dedup_by_key(|(w, _, _)| *w);
    Some(Image { url, width, height, smaller })
}

fn video_url(m: &Value) -> Option<String> {
    m["video_versions"].get(0)?["url"].as_str().filter(|u| !u.is_empty()).map(str::to_owned)
}

/// Every string anywhere in `v`.
fn strings(v: &Value, f: &mut impl FnMut(&str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, f)),
        Value::Object(o) => o.values().for_each(|x| strings(x, f)),
        _ => {}
    }
}

/// Name/value bindings in a web Bloks expression, in order:
/// `(f4i, (dkc, "a", "b", "c"), (dkc, "x", (ety, 8), null))` → `[a=x, b=8, c=""]`. Only strings and
/// `(ety, n)` numbers have values; anything else binds to "".
fn bloks_bindings(s: &str) -> Vec<std::collections::HashMap<String, String>> {
    // A quoted Bloks string at the start of `s`, unescaped, and the rest after it.
    fn quoted(s: &str) -> Option<(String, &str)> {
        let s = s.strip_prefix('"')?;
        let (mut out, mut chars) = (String::new(), s.char_indices());
        // `\uXXXX` code units, kept until a surrogate pair is complete (emoji are two).
        let mut units: Vec<u16> = Vec::new();
        while let Some((i, c)) = chars.next() {
            if c == '\\' && chars.clone().next().map(|(_, c)| c) == Some('u') {
                chars.next();
                let hex: String = (0..4).filter_map(|_| chars.next().map(|(_, c)| c)).collect();
                units.extend(u16::from_str_radix(&hex, 16).ok());
                continue;
            }
            if !units.is_empty() {
                out.push_str(&String::from_utf16_lossy(&std::mem::take(&mut units)));
            }
            match c {
                '\\' => out.extend(chars.next().map(|(_, c)| c)),
                '"' => return Some((out, &s[i + 1..])),
                c => out.push(c),
            }
        }
        None
    }
    // `(…)` at the start of `s` with nesting and quoted strings: its inside and the rest.
    fn group(s: &str) -> Option<(&str, &str)> {
        let (mut depth, mut in_str, mut esc) = (0, false, false);
        for (i, c) in s.char_indices() {
            match c {
                _ if esc => esc = false,
                '\\' if in_str => esc = true,
                '"' => in_str = !in_str,
                '(' if !in_str => depth += 1,
                ')' if !in_str => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((&s[1..i], &s[i + 1..]));
                    }
                }
                _ => {}
            }
        }
        None
    }
    // The items of a `(dkc, …)` tuple's inside (after "dkc, ").
    fn items(mut s: &str) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            s = s.trim_start_matches([' ', ',']);
            if s.is_empty() {
                return out;
            }
            if s.starts_with('"') {
                let Some((v, rest)) = quoted(s) else { return out };
                out.push(v);
                s = rest;
            } else if s.starts_with('(') {
                let Some((inner, rest)) = group(s) else { return out };
                out.push(inner.strip_prefix("ety, ").unwrap_or("").to_owned());
                s = rest;
            } else {
                let end = s.find(',').unwrap_or(s.len());
                out.push(String::new());
                s = &s[end..];
            }
        }
    }
    let mut out = Vec::new();
    for (at, _) in s.match_indices("(f4i, (dkc, ") {
        let Some((inner, _)) = group(&s[at..]) else { continue };
        let inner = inner.trim_start_matches("f4i, ");
        let Some((names, rest)) = group(inner) else { continue };
        let Some((values, _)) = group(rest.trim_start_matches([' ', ','])) else { continue };
        let (names, values) = (items(names.trim_start_matches("dkc, ")), items(values.trim_start_matches("dkc, ")));
        if names.len() == values.len() && names.iter().all(|n| !n.is_empty()) {
            out.push(names.into_iter().zip(values).collect());
        }
    }
    out
}

/// A thin post (id, shortcode, a thumbnail, its author's username) for grids and lists; opening one
/// loads the rest.
fn thin_post(id: &str, code: &str, image: &str, username: &str) -> Option<Post> {
    let pk = id.split('_').next()?;
    (pk.bytes().all(|b| b.is_ascii_digit()) && !pk.is_empty() && image.starts_with("https://"))
        .then(|| json!({"id": id, "pk": pk, "code": code, "user": {"username": username}, "image_versions2": {"candidates": [{"url": image, "width": 240, "height": 240}]}}))
        .as_ref()
        .and_then(parse_post)
}

/// Liked posts on the Likes screen (`media_id`, `media_code`, `media_image_url`).
fn parse_liked_bloks(s: &str) -> Vec<Post> {
    bloks_bindings(s).iter().filter_map(|b| thin_post(b.get("media_id")?, b.get("media_code")?, b.get("media_image_url")?, "")).collect()
}

/// One of your comments from the Comments screen, with the post it's on.
#[derive(Debug, Clone, PartialEq)]
pub struct MyComment {
    pub text: String,
    /// Instagram's own relative time ("17h").
    pub ago: String,
    pub post: Post,
}

/// Your comments on the Comments screen: `comments_info` items, each matched to its post's
/// `post_info` (which carries the thumbnail) by `post_id`.
fn parse_comments_bloks(s: &str) -> Vec<MyComment> {
    let b = bloks_bindings(s);
    let image_of = |post: &str| b.iter().find(|x| x.contains_key("post_image_url") && x.get("post_id").map(String::as_str) == Some(post)).and_then(|x| x.get("post_image_url").cloned());
    b.iter()
        .filter(|x| x.contains_key("comment_text") && x.get("user_created_this_comment").is_some())
        .filter_map(|x| {
            let post_id = x.get("post_id")?;
            let post = thin_post(post_id, x.get("post_media_code")?, &image_of(post_id)?, x.get("post_author_username").map_or("", String::as_str))?;
            Some(MyComment { text: x.get("comment_text")?.clone(), ago: x.get("comment_time").cloned().unwrap_or_default(), post })
        })
        .collect()
}

pub fn parse_post(m: &Value) -> Option<Post> {
    let id = m["id"].as_str()?.to_owned();
    let slides: Vec<Image> = m["carousel_media"].as_array().into_iter().flatten().filter_map(best_image).collect();
    let image = slides.first().cloned().or_else(|| best_image(m));
    Some(Post {
        id,
        pk: s(&m["pk"]),
        code: s(&m["code"]),
        username: s(&m["user"]["username"]),
        user_id: s(&m["user"]["pk"]),
        avatar_url: s(&m["user"]["profile_pic_url"]),
        caption: s(&m["caption"]["text"]),
        like_count: m["like_count"].as_u64().unwrap_or(0),
        comment_count: m["comment_count"].as_u64().unwrap_or(0),
        repost_count: m["media_repost_count"].as_u64().unwrap_or(0),
        share_count: m["reshare_count"].as_u64().unwrap_or(0),
        has_liked: m["has_liked"].as_bool().unwrap_or(false),
        taken_at: m["taken_at"].as_i64().unwrap_or(0),
        media_type: m["media_type"].as_u64().unwrap_or(1) as u8,
        image,
        carousel_count: m["carousel_media_count"].as_u64().unwrap_or(0) as u32,
        slides,
        is_verified: m["user"]["is_verified"].as_bool().unwrap_or(false),
        video_url: video_url(m).or_else(|| m["carousel_media"].as_array().into_iter().flatten().find_map(video_url)),
    })
}

pub fn parse_user(u: &Value) -> Option<UserRef> {
    let username = u["username"].as_str().filter(|s| !s.is_empty())?.to_owned();
    Some(UserRef {
        pk: Some(s(&u["pk"])).filter(|p| !p.is_empty()).unwrap_or_else(|| s(&u["id"])),
        username,
        full_name: s(&u["full_name"]),
        avatar_url: s(&u["profile_pic_url"]),
        is_verified: u["is_verified"].as_bool().unwrap_or(false),
        you_follow: u["friendship_status"]["following"].as_bool(),
    })
}

/// Comments hang off a connection whose root name varies by query version: take the first
/// `edges` list whose nodes carry comment `text`.
pub fn parse_comments(v: &Value) -> Vec<Comment> {
    fn find<'a>(v: &'a Value) -> Option<&'a Vec<Value>> {
        match v {
            Value::Object(m) => {
                if let Some(e) = m.get("edges").and_then(Value::as_array).filter(|e| e.first().is_some_and(|x| x["node"]["text"].is_string())) {
                    return Some(e);
                }
                m.values().find_map(find)
            }
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    find(&v["data"])
        .into_iter()
        .flatten()
        .map(|e| comment_node(&e["node"]))
        .collect()
}

/// One comment object; the GraphQL nodes and the REST `child_comments` items share these fields.
fn comment_node(n: &Value) -> Comment {
    Comment {
        id: s(&n["pk"]),
        username: s(&n["user"]["username"]),
        user_id: s(&n["user"]["pk"]),
        avatar_url: s(&n["user"]["profile_pic_url"]),
        text: s(&n["text"]),
        created_at: n["created_at"].as_i64().unwrap_or(0),
        likes: n["comment_like_count"].as_u64().unwrap_or(0),
        replies: n["child_comment_count"].as_u64().unwrap_or(0),
        gif: comment_gif(n),
    }
}

/// `giphy_media_info`, read as Instagram's web does: the Instagram-hosted copy at fixed height,
/// its WebP when there is one (smaller, and animates without a GIF decoder).
fn comment_gif(n: &Value) -> Option<(String, u32, u32)> {
    let f = &n["giphy_media_info"]["first_party_cdn_proxied_images"]["fixed_height"];
    let url = f["webp"].as_str().filter(|u| !u.is_empty()).or_else(|| f["url"].as_str()).filter(|u| !u.is_empty())?;
    let dim = |k: &str| f[k].as_u64().or_else(|| f[k].as_str().and_then(|v| v.parse().ok())).unwrap_or(200) as u32;
    Some((url.to_owned(), dim("width"), dim("height")))
}

/// Replies under a comment (`/api/v1/media/{id}/comments/{pk}/child_comments/` → `child_comments`).
pub fn parse_replies(v: &Value) -> Vec<Comment> {
    v["child_comments"].as_array().into_iter().flatten().map(comment_node).collect()
}

/// A song you can put on a note.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub audio_asset_id: String,
    pub audio_cluster_id: String,
    pub cover_url: String,
    pub duration_ms: u64,
    /// Where the note's 30 s clip starts: Instagram's first highlight.
    pub start_ms: u64,
    pub preview_url: String,
    pub explicit: bool,
}

/// A note's song clip length, as Instagram's composer picks it.
const NOTE_CLIP_MS: u64 = 30_000;

/// `xfb_ig_audio_search`: the search session id (sent back when posting) and the songs.
pub fn parse_music_search(v: &Value) -> (String, Vec<Track>) {
    let root = &v["data"]["xfb_ig_audio_search"];
    let tracks = root["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let t = &i["track"];
            let track = Track {
                title: s(&t["title"]),
                artist: s(&t["display_artist"]),
                audio_asset_id: s(&t["audio_asset_id"]),
                audio_cluster_id: s(&t["audio_cluster_id"]),
                cover_url: s(&t["cover_artwork_uri"]),
                duration_ms: t["duration_in_ms"].as_u64().unwrap_or(0),
                start_ms: t["highlight_start_times_in_ms"][0].as_u64().unwrap_or(0),
                preview_url: s(&t["web_30s_preview_download_url"]),
                explicit: t["is_explicit"].as_bool().unwrap_or(false),
            };
            (!track.audio_asset_id.is_empty() && !track.audio_cluster_id.is_empty()).then_some(track)
        })
        .collect();
    (s(&root["alacorn_session_id"]), tracks)
}

/// The note mutation's variables, as instagram.com's composer sends them; `music` is the song with
/// the search's alacorn and browse session ids.
pub fn note_vars(text: &str, music: Option<(&Track, &str, &str)>) -> Value {
    let info = music.map(|(t, alacorn, browse)| {
        let clip = if t.duration_ms > 0 { NOTE_CLIP_MS.min(t.duration_ms.saturating_sub(t.start_ms).max(1)) } else { NOTE_CLIP_MS };
        json!({ "music_note_create_info": {
            "alacorn_session_id": alacorn,
            "audio_asset_id": t.audio_asset_id,
            "audio_cluster_id": t.audio_cluster_id,
            "browse_session_id": browse,
            "duration": clip,
            "start_time": t.start_ms,
        }})
    });
    json!({ "input": {
        "additional_params": { "note_create_params": {
            "note_create_info": info,
            "note_style": if music.is_some() { 1 } else { 0 },
            "text": text,
        }},
        "audience": 0,
        "inbox_tray_item_type": "note",
    }})
}

pub fn parse_profile(v: &Value) -> Option<Profile> {
    let u = &v["data"]["user"];
    if !u.is_object() {
        return None;
    }
    let n = |x: &Value| x.as_u64().unwrap_or(0);
    Some(Profile {
        user_id: Some(s(&u["pk"])).filter(|p| !p.is_empty()).unwrap_or_else(|| s(&u["id"])),
        username: s(&u["username"]),
        full_name: s(&u["full_name"]),
        biography: s(&u["biography"]),
        avatar_url: u["hd_profile_pic_url_info"]["url"].as_str().map(str::to_owned).unwrap_or_else(|| s(&u["profile_pic_url"])),
        posts: n(&u["media_count"]),
        followers: n(&u["follower_count"]),
        following: n(&u["following_count"]),
        is_private: u["is_private"].as_bool().unwrap_or(false),
        is_verified: u["is_verified"].as_bool().unwrap_or(false),
        you_follow: u["friendship_status"]["following"].as_bool().unwrap_or(false),
        requested: u["friendship_status"]["outgoing_request"].as_bool().unwrap_or(false),
        mutual_count: n(&u["mutual_followers_count"]),
    })
}

/// The first list of people anywhere under `data` (likers and follow lists hang off root fields
/// whose names vary): an array of user dicts, or of `{node: user}` / `{user: user}` wrappers.
/// The first http(s) URL anywhere in `v` (`uri`, `url`, or an image candidates list).
fn first_url(v: &Value) -> Option<String> {
    match v {
        Value::String(u) if u.starts_with("http") => Some(u.clone()),
        Value::Array(a) => a.iter().find_map(first_url),
        Value::Object(o) => o.values().find_map(first_url),
        _ => None,
    }
}

/// The first list of posts anywhere under `v`: items that are media (`code` + `pk`/`id`) or wrap one
/// (`media`, `node`, `node.media`). The reposts grid's root and wrapper names change between versions.
fn media_list(v: &Value) -> Vec<Post> {
    let unwrap = |i: &Value| -> Value {
        for m in [&i["media"], &i["node"]["media"], &i["node"]] {
            if m["code"].is_string() {
                return m.clone();
            }
        }
        i.clone()
    };
    match v {
        Value::Array(a) if a.iter().any(|i| unwrap(i)["code"].is_string()) => a.iter().filter_map(|i| parse_post(&unwrap(i))).collect(),
        Value::Array(a) => a.iter().map(media_list).find(|p| !p.is_empty()).unwrap_or_default(),
        Value::Object(o) => o.values().map(media_list).find(|p| !p.is_empty()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `{users: [...], next_max_id}` from the friendships endpoints; no `next_max_id` means the end.
pub fn parse_follow_page(v: &Value) -> Page<UserRef> {
    let next = match &v["next_max_id"] {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    Page { items: v["users"].as_array().into_iter().flatten().filter_map(parse_user).collect(), next_cursor: next }
}

/// Percent-encode everything but unreserved characters, for a query-string value.
fn url_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn parse_user_list(v: &Value) -> Vec<UserRef> {
    fn user_of(x: &Value) -> Option<UserRef> {
        parse_user(x).or_else(|| parse_user(&x["node"])).or_else(|| parse_user(&x["user"]))
    }
    fn find(v: &Value) -> Option<Vec<UserRef>> {
        match v {
            Value::Array(a) if a.first().and_then(user_of).is_some() => Some(a.iter().filter_map(user_of).collect()),
            Value::Array(a) => a.iter().find_map(find),
            Value::Object(m) => m.values().find_map(find),
            _ => None,
        }
    }
    find(&v["data"]).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SearchResults {
    pub users: Vec<UserRef>,
    /// (name without '#', subtitle such as "1.2M posts")
    pub hashtags: Vec<(String, String)>,
    /// (location id, title, subtitle)
    pub places: Vec<(String, String, String)>,
}

pub fn parse_search_all(v: &Value) -> SearchResults {
    let c = &v["data"]["xdt_api__v1__fbsearch__topsearch_connection"];
    let list = |k: &str| c[k].as_array().cloned().unwrap_or_default();
    SearchResults {
        users: parse_search(v),
        hashtags: list("hashtags").iter().filter_map(|h| Some((h["hashtag"]["name"].as_str()?.to_owned(), s(&h["hashtag"]["search_result_subtitle"])))).collect(),
        places: list("places")
            .iter()
            .filter_map(|p| {
                let p = &p["place"];
                let id = p["location"]["pk"].as_str().map(str::to_owned).or_else(|| p["location"]["pk"].as_i64().map(|n| n.to_string()))?;
                let title = p["title"].as_str().or(p["location"]["name"].as_str())?.to_owned();
                Some((id, title, s(&p["subtitle"])))
            })
            .collect(),
    }
}

pub fn parse_search(v: &Value) -> Vec<UserRef> {
    let users = &v["data"]["xdt_api__v1__fbsearch__topsearch_connection"]["users"];
    let mut rows: Vec<(i64, UserRef)> = users.as_array().into_iter().flatten().filter_map(|r| Some((r["position"].as_i64().unwrap_or(i64::MAX), parse_user(&r["user"])?))).collect();
    rows.sort_by_key(|r| r.0);
    rows.into_iter().map(|r| r.1).collect()
}

pub fn parse_created_comment(v: &Value) -> Option<Comment> {
    let c = &v["data"]["xig_comment_create"]["comment"];
    Some(Comment {
        id: Some(s(&c["pk"])).filter(|p| !p.is_empty())?,
        username: s(&c["user"]["username"]),
        user_id: Some(s(&c["user"]["pk"])).filter(|p| !p.is_empty()).unwrap_or_else(|| s(&c["user"]["id"])),
        avatar_url: s(&c["user"]["profile_pic_url"]),
        text: s(&c["text"]),
        created_at: c["created_at"].as_i64().unwrap_or(0),
        likes: 0,
        replies: 0,
        gif: comment_gif(c),
    })
}

/// `IGDOfflineThreadingID.generateOfflineThreadingID`: (ms << 22 | 22 random bits), low 63 bits, decimal.
pub fn offline_threading_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let rand = std::collections::hash_map::RandomState::new().build_hasher().finish() & 0x3F_FFFF;
    ((ms << 22 | rand) & (u64::MAX >> 1)).to_string()
}

pub fn parse_highlights(v: &Value) -> Vec<Highlight> {
    // The tray hangs off a connection whose root name varies; find its `edges`.
    fn find<'a>(v: &'a Value) -> Option<&'a Value> {
        match v {
            Value::Object(m) => m.get("highlights").or_else(|| m.values().find_map(find)),
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let Some(conn) = find(&v["data"]) else { return Vec::new() };
    edges(conn)
        .map(|n| Highlight {
            id: s(&n["id"]),
            title: s(&n["title"]),
            cover_url: n["cover_media"]["cropped_image_version"]["url"].as_str().map(str::to_owned).unwrap_or_default(),
        })
        .filter(|h| !h.id.is_empty())
        .collect()
}

/// `story_fullscreen?reel_id=archiveDay%3A1&feeditem_id=2_3&…` → (reel id, frame id).
fn story_destination(dest: &str) -> Option<(String, String)> {
    let query = dest.strip_prefix("story_fullscreen?")?;
    let param = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).map(|v| v.replace("%3A", ":").replace("%3a", ":"));
    Some((param("reel_id").filter(|r| !r.is_empty())?, param("feeditem_id").unwrap_or_default()))
}

pub fn parse_activity(v: &Value) -> Vec<Activity> {
    let inbox = &v["data"]["xdt_activity_inbox"];
    let rows = |key: &str, is_new: bool| -> Vec<Activity> {
        inbox[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| {
                let a = &n["args"];
                let user = &a["users"][0];
                // `media` is one object today; older answers had a list.
                let media = if a["media"].is_array() { &a["media"][0] } else { &a["media"] };
                Activity {
                    id: s(&n["pk"]),
                    username: a["profile_name"].as_str().map(str::to_owned).unwrap_or_else(|| s(&user["username"])),
                    user_id: s(&user["pk"]),
                    avatar_url: a["profile_image"].as_str().map(str::to_owned).unwrap_or_else(|| s(&user["profile_pic_url"])),
                    text: s(&a["text"]),
                    timestamp: a["timestamp"].as_f64().map(|t| t as i64).unwrap_or(0),
                    thumbnail_url: media["image"].as_str().or_else(|| media["image"]["url"].as_str()).map(str::to_owned),
                    following: a["inline_follow"].is_object().then(|| user["friendship_status"]["following"].as_bool().unwrap_or(false)),
                    media_id: media["id"].as_str().filter(|i| !i.is_empty()).map(str::to_owned),
                    story: story_destination(a["destination"].as_str().unwrap_or("")),
                    is_new,
                }
            })
            .collect()
    };
    let mut out = rows("new_stories", true);
    out.extend(rows("old_stories", false));
    out
}

pub fn parse_suggested(v: &Value) -> Vec<Suggestion> {
    v["data"]["ayml"]["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["items"].as_array().into_iter().flatten())
        .filter(|i| !i["user"]["friendship_status"]["following"].as_bool().unwrap_or(false))
        .map(|i| {
            let u = &i["user"];
            Suggestion {
                user_id: s(&u["pk"]),
                username: s(&u["username"]),
                full_name: s(&u["full_name"]),
                avatar_url: s(&u["profile_pic_url"]),
                context: s(&i["social_context"]),
                facepile_urls: i["social_context_facepile_users"].as_array().into_iter().flatten().map(|f| s(&f["profile_pic_url"])).collect(),
                following: false,
            }
        })
        .collect()
}

pub fn parse_tray(v: &Value) -> Vec<TrayReel> {
    v["data"]["xdt_api__v1__feed__reels_tray"]["tray"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| TrayReel {
            id: s(&r["id"]),
            username: s(&r["user"]["username"]),
            avatar_url: s(&r["user"]["profile_pic_url"]),
            // `seen` is the timestamp the viewer reached; caught up when it covers the latest item.
            seen: r["seen"].as_i64().unwrap_or(0) >= r["latest_reel_media"].as_i64().unwrap_or(i64::MAX),
            close: r["has_besties_media"].as_bool().unwrap_or(false) || r["latest_besties_reel_media"].as_i64().is_some_and(|b| b > r["seen"].as_i64().unwrap_or(0)),
        })
        .collect()
}

/// What a non-text message is, for inbox previews ("You sent a photo", "alex sent a reel").
pub fn sent_what(m: &DirectMessage) -> &'static str {
    match (&m.share, &m.media) {
        _ if m.view_once.is_some() => "a photo",
        _ if m.audio_ms.is_some() => "a voice message",
        (Some(s), _) if s.decoration == "REEL" => "a reel",
        (Some(_), _) => "a post",
        (None, Some(x)) if m.sticker => if x.animated.is_some() { "a GIF" } else { "a sticker" },
        (None, Some(x)) if x.animated.is_some() => "a GIF",
        (None, Some(x)) if x.video => "a video",
        (None, Some(_)) => "a photo",
        (None, None) => "an attachment",
    }
}

/// Instagram's own row wording (its `IGDReactionSnippetGenerator`) from the log entry's generic
/// "Liked a message" / "Reacted 💞 to a message": yours, theirs in a 1:1, or someone's in a group.
pub fn reaction_preview(snippet: &str, mine: bool, group: bool, reactor: Option<&str>) -> String {
    let emoji = snippet.strip_prefix("Reacted ").and_then(|s| s.split(" to ").next()).filter(|e| !matches!(*e, "\u{2764}" | "\u{2764}\u{fe0f}"));
    match (mine, group, emoji) {
        (true, _, None) => "You liked a message".into(),
        (true, _, Some(e)) => format!("You reacted {e} to a message"),
        (false, false, None) => "Liked your message".into(),
        (false, false, Some(e)) => format!("Reacted {e} to your message"),
        (false, true, None) => format!("{} liked your message", reactor.unwrap_or("Someone")),
        (false, true, Some(e)) => format!("{} reacted {e} to your message", reactor.unwrap_or("Someone")),
    }
}

pub fn parse_inbox(v: &Value) -> Page<InboxThread> {
    // Inbox: `get_slide_mailbox_for_iris_subscription`; older pages: `fetch__SlideMailbox`; requests
    // folder: `get_slide_mailbox`, aliased `pendingMailbox` next to the hidden ones' `spamMailbox`.
    let root = ["get_slide_mailbox_for_iris_subscription", "fetch__SlideMailbox", "get_slide_mailbox", "pendingMailbox"].iter().map(|k| &v["data"][*k]).find(|r| r.is_object()).unwrap_or(&Value::Null);
    parse_mailbox(root)
}

/// One mailbox object (`threads_by_folder` and its page info).
pub fn parse_mailbox(root: &Value) -> Page<InboxThread> {
    let conn = &root["threads_by_folder"];
    let items = edges(conn)
        .filter_map(|n| {
            let t = &n["as_ig_direct_thread"];
            let me = s(&t["viewer"]["interop_messaging_user_fbid"]);
            let receipts = t["slide_read_receipts"].as_array().cloned().unwrap_or_default();
            let msgs = parse_messages(t);
            // Inbox messages carry only the sender's messaging id; the thread's users map it to a name.
            let name_of = |fbid: &str| t["users"].as_array().into_iter().flatten().find(|u| s(&u["interop_messaging_user_fbid"]) == fbid).map(|u| s(&u["username"])).filter(|n| !n.is_empty());
            let last_message = msgs.iter().filter(|m| !m.log).max_by_key(|m| m.timestamp_ms).cloned().map(|mut m| {
                if m.sender_username.is_empty() {
                    m.sender_username = name_of(&m.sender_fbid).unwrap_or_default();
                }
                m
            });
            let is_group = t["is_group"].as_bool().unwrap_or(false);
            // A reaction newer than the last message is what Instagram's row shows instead.
            let reaction_preview = msgs
                .iter()
                .filter(|m| m.log && (m.snippet.starts_with("Liked") || m.snippet.starts_with("Reacted")))
                .max_by_key(|m| m.timestamp_ms)
                .filter(|r| last_message.as_ref().is_none_or(|l| r.timestamp_ms > l.timestamp_ms))
                .map(|r| {
                    reaction_preview(&r.snippet, r.sender_fbid == me, is_group, name_of(&r.sender_fbid).as_deref())
                });
            // `marked_as_unread` is only the manual "Mark as unread" flag; real unread is a message from
            // someone else newer than your own read watermark. No receipt of yours = treat as read.
            let my_wm = receipts.iter().find(|r| s(&r["participant_fbid"]) == me).and_then(|r| num(&r["watermark_timestamp_ms"]));
            let unseen = matches!((&last_message, my_wm), (Some(m), Some(wm)) if m.sender_fbid != me && m.timestamp_ms > wm);
            // Nicknames name people by messaging id (`eimu_id`), the users' `interop_messaging_user_fbid`.
            let nickname_of = |fbid: &str| t["nicknames"].as_array().into_iter().flatten().find(|n| s(&n["eimu_id"]) == fbid).map(|n| s(&n["nickname"])).unwrap_or_default();
            Some(InboxThread {
                id: n["id"].as_str()?.to_owned(),
                thread_key: s(&t["thread_key"]),
                title: s(&t["thread_title"]),
                usernames: t["users"].as_array().into_iter().flatten().map(|u| s(&u["username"])).collect(),
                avatar_urls: t["users"].as_array().into_iter().flatten().map(|u| s(&u["profile_pic_url"])).collect(),
                user_ids: t["users"].as_array().into_iter().flatten().map(|u| s(&u["id"])).collect(),
                last_activity_ms: t["last_activity_timestamp_ms"].as_str().and_then(|x| x.parse().ok()).or(t["last_activity_timestamp_ms"].as_i64()).unwrap_or(0),
                unread: unseen || t["marked_as_unread"].as_bool().unwrap_or(false),
                muted: t["is_muted"].as_bool().unwrap_or(false),
                viewer_fbid: s(&t["viewer"]["interop_messaging_user_fbid"]),
                last_message,
                reaction_preview,
                is_group,
                pinned: t["is_pin"].as_bool().unwrap_or(false),
                image_url: ["thread_image", "image", "group_image", "thread_picture"].iter().find_map(|k| first_url(&t[*k])).unwrap_or_default(),
                nicknames: t["users"].as_array().into_iter().flatten().map(|u| nickname_of(&s(&u["interop_messaging_user_fbid"]))).collect(),
                user_fbids: t["users"].as_array().into_iter().flatten().map(|u| s(&u["interop_messaging_user_fbid"])).collect(),
                thread_id: s(&t["thread_id"]),
                viewer_nickname: nickname_of(&me),
                viewer_read_ms: my_wm.unwrap_or(0),
                seen_by_others_ms: {
                    receipts
                        .iter()
                        .filter(|r| s(&r["participant_fbid"]) != me)
                        .filter_map(|r| num(&r["watermark_timestamp_ms"]))
                        .max()
                        .unwrap_or(0)
                },
            })
        })
        .collect();
    // Older pages are fetched on the mailbox node, so the cursor carries its id.
    let mailbox = s(&root["id"]);
    // The first page says `has_next_page: false` even when older chats exist; its `end_cursor` still
    // pages on. Callers stop when a page brings nothing new.
    let next = conn["page_info"]["end_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
    Page { items, next_cursor: next.map(|c| if mailbox.is_empty() { c } else { format!("{mailbox}|{c}") }) }
}

/// Each inbox thread's `thread_id` (what mark-as-read takes), keyed by `InboxThread::id`.
pub fn parse_thread_ids(v: &Value) -> Vec<(String, String)> {
    edges(&v["data"]["get_slide_mailbox_for_iris_subscription"]["threads_by_folder"])
        .filter_map(|n| Some((n["id"].as_str()?.to_owned(), s(&n["as_ig_direct_thread"]["thread_id"]))))
        .filter(|(_, t)| !t.is_empty())
        .collect()
}

/// Every post under `v`: objects at a `media` key that parse as posts (Explore's sections, saved
/// items), in order, without repeats.
pub fn collect_media(v: &Value) -> Vec<Post> {
    fn walk(v: &Value, out: &mut Vec<Post>, seen: &mut std::collections::HashSet<String>) {
        match v {
            Value::Object(m) => {
                if let Some(media) = m.get("media").filter(|x| x.is_object())
                    && let Some(p) = parse_post(media)
                    && seen.insert(p.id.clone())
                {
                    out.push(p);
                }
                for (k, x) in m {
                    if k != "media" {
                        walk(x, out, seen);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out, seen)),
            _ => {}
        }
    }
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::new());
    walk(v, &mut out, &mut seen);
    out
}

/// `outgoing_request: true` anywhere in a follow response (shape varies: `friendship_status` or flat).
fn follow_requested(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.get("outgoing_request").and_then(Value::as_bool) == Some(true) || m.values().any(follow_requested),
        _ => false,
    }
}

/// `for (;;);{"payload":{"metadata":[{"image_id":…}]}}` → the uploaded attachment's id.
pub fn parse_upload(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body.trim_start_matches("for (;;);")).map_err(|_| "upload: non-JSON body".to_owned())?;
    if let Some(e) = v["errorSummary"].as_str() {
        return Err(format!("upload: {e}"));
    }
    let m = &v["payload"]["metadata"];
    let m = if m.is_array() { &m[0] } else { m.as_object().and_then(|o| o.values().next()).unwrap_or(&Value::Null) };
    ["fbid", "image_id", "video_id", "audio_id", "gif_id", "file_id"]
        .iter()
        .find_map(|k| m[*k].as_str().map(str::to_owned).or_else(|| m[*k].as_u64().map(|n| n.to_string())))
        .ok_or_else(|| "upload: no attachment id in the response".to_owned())
}

pub fn parse_gifs(v: &Value) -> Vec<Gif> {
    edges(&v["data"]["xig_igd_stickers_query"]["sections"])
        .flat_map(|sec| edges(&sec["stickers"]).cloned().collect::<Vec<_>>())
        .filter_map(|n| {
            let (mp4, webp) = (&n["animated_info"]["mp4"], &n["animated_info"]["webp"]);
            let dims = if mp4.is_object() { mp4 } else { webp };
            let g = Gif { id: s(&n["id"]), mp4_url: s(&mp4["url"]), webp_url: s(&webp["url"]), width: num(&dims["width"]).unwrap_or(0) as u32, height: num(&dims["height"]).unwrap_or(0) as u32, alt: s(&n["alt_text"]) };
            (!g.mp4_url.is_empty() || !g.webp_url.is_empty()).then_some(g)
        })
        .filter(|g| !g.id.is_empty())
        .collect()
}

pub fn parse_notes_tray(v: &Value) -> Vec<(UserRef, String, Option<String>)> {
    let d = &v["data"];
    let items = d["response"]["inbox_tray_items"].as_array().or(d["xdt_get_inbox_tray_items"]["inbox_tray_items"].as_array());
    items
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let n = &i["note_dict"];
            let u = &i["pog_info"]["pog_users"][0];
            let pk = Some(s(&u["id"])).filter(|p| !p.is_empty()).unwrap_or_else(|| s(&n["author_id"]));
            let user = UserRef { pk, username: s(&u["username"]), full_name: s(&u["full_name"]), avatar_url: s(&u["profile_pic_url"]), is_verified: false, you_follow: None };
            Some((user, note_text(n)?, note_audio(n)))
        })
        .filter(|(u, ..)| !u.pk.is_empty())
        .collect()
}

pub fn parse_note_audio(v: &Value) -> Option<String> {
    note_audio(v["data"]["xdt_get_inbox_tray_items"]["inbox_tray_items"].as_array()?.iter().map(|i| &i["note_dict"]).find(|n| n.is_object())?)
}

fn note_audio(n: &Value) -> Option<String> {
    let song = &n["note_response_info"]["music_note_response_info"]["music_info"]["music_asset_info"];
    song["web_30s_preview_download_url"].as_str().or(song["progressive_download_url"].as_str()).filter(|u| !u.is_empty()).map(str::to_owned)
}

pub fn parse_note(v: &Value) -> Option<String> {
    note_text(v["data"]["xdt_get_inbox_tray_items"]["inbox_tray_items"].as_array()?.iter().map(|i| &i["note_dict"]).find(|n| n.is_object())?)
}

fn note_text(n: &Value) -> Option<String> {
    if !n.is_object() {
        return None;
    }
    // Text, a song ("♫ title · artist"), or both on two lines (text first).
    let text = n["text"].as_str().map(str::trim).filter(|t| !t.is_empty());
    let song = &n["note_response_info"]["music_note_response_info"]["music_info"]["music_asset_info"];
    let music = song["title"].as_str().filter(|t| !t.is_empty()).map(|title| match song["display_artist"].as_str().filter(|a| !a.is_empty()) {
        Some(artist) => format!("\u{266B} {title} · {artist}"),
        None => format!("\u{266B} {title}"),
    });
    match (text, music) {
        (Some(t), Some(m)) => Some(format!("{t}\n{m}")),
        (Some(t), None) => Some(t.to_owned()),
        (None, m) => m,
    }
}

pub fn parse_messages(v: &Value) -> Vec<DirectMessage> {
    parse_messages_page(v).0
}

/// Messages plus the cursor of the older page. Like the inbox, `has_next_page` can say `false` while
/// older messages exist, so any `end_cursor` on a non-empty page is followed; an empty page ends it.
pub fn parse_messages_page(v: &Value) -> (Vec<DirectMessage>, Option<String>) {
    // The message list hangs off whichever root field the query selects; find `slide_messages`.
    fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
        match v {
            Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|x| find(x, key))),
            Value::Array(a) => a.iter().find_map(|x| find(x, key)),
            _ => None,
        }
    }
    let Some(conn) = find(v, "slide_messages") else { return (Vec::new(), None) };
    let messages: Vec<DirectMessage> = edges(conn).filter_map(direct_message).collect();
    let next = conn["page_info"]["end_cursor"].as_str().filter(|c| !c.is_empty() && !messages.is_empty()).map(str::to_owned);
    (messages, next)
}

/// `"123"` or `123` → 123.
fn num(v: &Value) -> Option<i64> {
    v.as_str().and_then(|x| x.parse().ok()).or(v.as_i64())
}

/// One `SlideMessage` node. `content.__typename` says what it is: `SlideMessageText`,
/// `…ImageContent` (`attachments[]`), `…VideosContent` (`videos[]`), `…AudiosContent`
/// (`audio_attachments[]`), sticker/share XMAs (`preview_url`), `…AdminText` (log lines).
fn direct_message(n: &Value) -> Option<DirectMessage> {
    let c = &n["content"];
    let size = |x: &Value, url: &Value| {
        let url = url.as_str().filter(|u| !u.is_empty())?;
        Some((url.to_owned(), num(&x["preview_width"]).unwrap_or(0) as u32, num(&x["preview_height"]).unwrap_or(0) as u32))
    };
    let image = c["attachments"].get(0).and_then(|a| size(a, if a["preview_cdn_url"].is_string() { &a["preview_cdn_url"] } else { &a["attachment_cdn_url"] }));
    let video = c["videos"].get(0).and_then(|a| size(a, &a["preview_cdn_url"]));
    let xma = size(c, &c["preview_url"]);
    let video_file = c["videos"].get(0).and_then(|a| a["attachment_cdn_url"].as_str()).filter(|u| !u.is_empty()).map(str::to_owned);
    // GIFs and GIF stickers: `animated_media[]` with a still and an mp4.
    let gif = c["animated_media"].get(0);
    let image = image.or_else(|| gif.and_then(|g| size(g, &g["preview_cdn_url"])));
    let fbid = c["attachments"].get(0).or(c["videos"].get(0)).map(|a| s(&a["attachment_fbid"])).unwrap_or_default();
    let animated = gif.and_then(|g| g["attachment_webp_url"].as_str()).filter(|u| !u.is_empty()).map(str::to_owned);
    let media = match (image, video, xma) {
        (Some((url, width, height)), _, _) | (None, None, Some((url, width, height))) => Some(DmMedia { url, width, height, video: false, video_url: None, fbid: fbid.clone(), animated: animated.clone() }),
        (None, Some((url, width, height)), _) => Some(DmMedia { url, width, height, video: true, video_url: video_file, fbid, animated: None }),
        _ => None,
    };
    // `is_quoted`: the card is what this replies to (a repost, a story…), not what was sent.
    let quoted = c["xma"]["is_quoted"].as_bool() == Some(true);
    let media = if quoted { None } else { media };
    let text = n["text_body"].as_str().or(c["xma_text_body"].as_str()).filter(|t| !t.is_empty() && media.is_none()).map(str::to_owned);
    let quote = quoted.then(|| {
        let x = &c["xma"];
        let img = if x["preview_image"].is_object() { &x["preview_image"] } else { &x["xmaPreviewImage"] };
        (s(&x["eyebrow_text"]), s(&img["url"]))
    });
    let user = &n["sender"]["user_dict"];
    Some(DirectMessage {
        // Renamed `message_id` → `id` in some builds and queries.
        id: n["message_id"].as_str().or(n["id"].as_str())?.to_owned(),
        sender_fbid: s(&n["sender_fbid"]),
        text,
        timestamp_ms: num(&n["timestamp_ms"]).unwrap_or(0),
        media,
        audio_ms: c["audio_attachments"].get(0).map(|a| num(&a["playable_duration_ms"]).unwrap_or(0) as u64),
        audio_url: c["audio_attachments"].get(0).and_then(|a| a["attachment_cdn_url"].as_str()).filter(|u| !u.is_empty()).map(str::to_owned),
        snippet: n["igd_snippet"].as_str().or(c["text_body"].as_str()).unwrap_or("").to_owned(),
        reactions: n["reactions"].as_array().into_iter().flatten().filter_map(|x| Some((x["reaction"].as_str()?.to_owned(), s(&x["sender_fbid"])))).collect(),
        sticker: gif.is_some_and(|g| g["is_sticker"].as_bool().unwrap_or(true)) || s(&n["content_type"]).contains("STICKER"),
        quote,
        share: (c["xma"].is_object() && !quoted).then(|| {
            let x = &c["xma"];
            let img = if x["preview_image"].is_object() { &x["preview_image"] } else { &x["xmaPreviewImage"] };
            DmShare {
                title: x["header_title_text"].as_str().or(x["xmaHeaderTitle"].as_str()).unwrap_or("").to_owned(),
                text: s(&c["xma_text_body"]),
                preview_url: s(&img["url"]),
                width: num(&img["width"]).unwrap_or(0) as u32,
                height: num(&img["height"]).unwrap_or(0) as u32,
                author_avatar: s(&x["header_icon"]["url"]),
                decoration: s(&img["preview_image_decoration_type"]),
                target_id: x["target_id"].as_str().map(str::to_owned).or_else(|| x["target_id"].as_i64().map(|i| i.to_string())).unwrap_or_default(),
                target_url: s(&x["target_url"]),
            }
        }),
        view_once: s(&c["__typename"]).starts_with("SlideMessageRaven").then(|| num(&c["view_mode"]).unwrap_or(0) != 0),
        sender_username: s(&user["username"]),
        sender_avatar: s(&user["profile_pic_url"]),
        sender_id: s(&user["id"]),
        sender_name: s(&n["sender"]["name"]),
        reply: n["replied_to_message"].is_object().then(|| {
            let r = &n["replied_to_message"];
            let text = r["text_body"].as_str().or(r["content"]["text_body"].as_str()).filter(|t| !t.is_empty()).unwrap_or("Attachment");
            (s(&r["sender_fbid"]), s(&r["sender"]["name"]), text.to_owned())
        }),
        reply_id: n["replied_to_message_id"].as_str().filter(|i| !i.is_empty()).map(str::to_owned),
        log: c["is_reaction_action_log"].as_bool().unwrap_or(false) || s(&n["content_type"]).ends_with("_LOG_XMAT"),
        call: (s(&n["content_type"]) == "IG_VIDEO_CALL_XMAT").then(|| c["text_fragments"].as_array().into_iter().flatten().filter_map(|f| f["plaintext"].as_str()).collect::<String>()),
        // Every other admin line (not reactions, not calls) is a chat event, already worded by Instagram.
        admin: (c["__typename"] == "SlideMessageAdminText" && !c["is_reaction_action_log"].as_bool().unwrap_or(false) && s(&n["content_type"]) != "IG_VIDEO_CALL_XMAT" && !s(&n["content_type"]).ends_with("_LOG_XMAT"))
            .then(|| c["text_fragments"].as_array().into_iter().flatten().filter_map(|f| f["plaintext"].as_str()).collect::<String>())
            .filter(|t| !t.trim().is_empty()),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn follow_page_reads_users_and_cursor() {
        let v = json!({"users":[{"pk":"5","username":"a"},{"pk":"6","username":"b"}],"next_max_id":"50"});
        let p = parse_follow_page(&v);
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.next_cursor.as_deref(), Some("50"));
        let end = parse_follow_page(&json!({"users":[{"pk":"7","username":"c"}]}));
        assert_eq!(end.next_cursor, None);
        assert_eq!(url_component("a b&c"), "a%20b%26c");
    }

    use super::*;

    #[test]
    fn inbox_cursor_carries_mailbox_id() {
        let v: Value = serde_json::from_str(r#"{"data":{"fetch__SlideMailbox":{"id":"mb1","threads_by_folder":{"edges":[{"node":{"id":"fb1","as_ig_direct_thread":{"thread_key":"k"}}}],"page_info":{"has_next_page":true,"end_cursor":"c2"}}}}}"#).unwrap();
        let p = parse_inbox(&v);
        assert_eq!((p.items.len(), p.next_cursor.as_deref()), (1, Some("mb1|c2")));
    }

    #[test]
    fn media_list_finds_nested_reposts() {
        let v: Value = serde_json::from_str(r#"{"x":{"timeline":{"items":[{"node":{"media":{"id":"1_2","code":"C"}}},{"media":{"id":"3_4","code":"D"}}]}}}"#).unwrap();
        let p = media_list(&v);
        assert_eq!(p.iter().map(|p| p.code.as_str()).collect::<Vec<_>>(), ["C", "D"]);
        assert!(media_list(&serde_json::json!({"users": [{"username": "a"}]})).is_empty());
    }

    #[test]
    fn feed_keeps_media_and_skips_ads() {
        let v = json!({"data":{"xdt_api__v1__feed__timeline__connection":{
            "edges":[
                {"node":{"ad":{"id":"x"},"media":null}},
                {"node":{"media":{"id":"1_2","code":"C","taken_at":5,"like_count":48,"comment_count":3,"has_liked":true,"media_type":8,"carousel_media_count":2,
                    "user":{"username":"u","profile_pic_url":"p"},"caption":{"text":"hi"},
                    "carousel_media":[{"image_versions2":{"candidates":[{"url":"small","width":320,"height":400},{"url":"big","width":1080,"height":1350}]}}]}}}],
            "page_info":{"has_next_page":true,"end_cursor":"cur"}}}});
        let page = parse_feed(&v);
        assert_eq!(page.next_cursor.as_deref(), Some("cur"));
        assert_eq!(page.items.len(), 1);
        let p = &page.items[0];
        assert_eq!((p.username.as_str(), p.like_count, p.has_liked, p.carousel_count), ("u", 48, true, 2));
        assert_eq!(p.image.as_ref().map(|i| i.url.as_str()), Some("big"));
    }

    #[test]
    fn captured_feed_page_parses() {
        // The capture's feed page holds only ads and explore stories, so zero posts and a cursor.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/feed_page.json");
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let page = parse_feed(&serde_json::from_str(&text).unwrap());
        assert!(page.items.is_empty());
        assert!(page.next_cursor.is_some());
    }

    #[test]
    fn replies_parse() {
        let v = json!({"child_comments":[{"pk":"r1","text":"yo","created_at":5,"comment_like_count":3,"user":{"pk":"8","username":"b","profile_pic_url":"p"}}],"has_more_head_child_comments":false,"status":"ok"});
        let r = parse_replies(&v);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].id.as_str(), r[0].username.as_str(), r[0].likes, r[0].created_at), ("r1", "b", 3, 5));
        assert!(parse_replies(&json!({"status":"ok"})).is_empty());
    }

    #[test]
    fn comments_parse_from_any_root() {
        let v = json!({"data":{"xdt_api__v1__media__media_id__comments__connection":{"edges":[
            {"node":{"pk":"c1","text":"Link","created_at":1700,"comment_like_count":2,"child_comment_count":1,"user":{"pk":"9","username":"ravi","profile_pic_url":"p"}}}]}}});
        let c = parse_comments(&v);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].username.as_str(), c[0].likes, c[0].replies, c[0].created_at), ("ravi", 2, 1, 1700));
        assert!(parse_comments(&json!({"data":{}})).is_empty());
    }

    #[test]
    fn liked_bloks_items() {
        let s = r#"(f4i, (dkc, "media_id", "media_code", "media_product_type", "media_type", "media_image_url", "location_name"), (dkc, "11_22", "AbC", "carousel_container", (ety, 8), "https:\/\/x.fbcdn.net\/v\/a.jpg?stp=s240", null))"#;
        let p = parse_liked_bloks(s);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].id.as_str(), p[0].pk.as_str(), p[0].code.as_str()), ("11_22", "11", "AbC"));
        assert_eq!(p[0].image.as_ref().map(|i| i.url.as_str()), Some("https://x.fbcdn.net/v/a.jpg?stp=s240"));
        assert!(parse_liked_bloks("nothing here").is_empty());
    }

    #[test]
    fn comments_bloks_items() {
        let s = r#"(f4i, (dkc, "post_author_username", "post_text", "post_image_url", "post_id", "post_media_code"), (dkc, "ana", "hi", "https:\/\/x.fbcdn.net\/p.jpg", "5_6", "Cd")) (f4i, (dkc, "comment_id", "comment_text", "comment_time", "user_image_url", "is_self_media", "user_created_this_comment", "post_author_username", "post_media_code", "post_id"), (dkc, "9", "nice, \"really\"", "17h", "https:\/\/u", (ety, 0), (ety, 1), "ana", "Cd", "5_6"))"#;
        let c = parse_comments_bloks(s);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].text.as_str(), c[0].ago.as_str(), c[0].post.id.as_str(), c[0].post.username.as_str()), ("nice, \"really\"", "17h", "5_6", "ana"));
        assert_eq!(c[0].post.image.as_ref().map(|i| i.url.as_str()), Some("https://x.fbcdn.net/p.jpg"));
        // Non-ASCII comes \u-escaped, emoji as surrogate pairs.
        let e = parse_comments_bloks(&s.replace("nice, \\\"really\\\"", "\\u10d4 \\ud83d\\ude4c"));
        assert_eq!(e[0].text, "\u{10d4} \u{1f64c}");
    }

    #[test]
    fn activity_media_is_an_object() {
        let v = json!({"data":{"xdt_activity_inbox":{"new_stories":[
            {"pk":"n1","args":{"text":"x liked your comment","timestamp":5,"users":[{"pk":"1","username":"x"}],"media":{"id":"11_22","image":{"url":"https://t"}}}},
            {"pk":"n2","args":{"text":"y","timestamp":6,"users":[],"media":[{"id":"33_44","image":"https://u"}]}}]}}});
        let rows = parse_activity(&v);
        assert_eq!((rows[0].media_id.as_deref(), rows[0].thumbnail_url.as_deref()), (Some("11_22"), Some("https://t")));
        assert_eq!((rows[1].media_id.as_deref(), rows[1].thumbnail_url.as_deref()), (Some("33_44"), Some("https://u")));
        assert_eq!(story_destination("story_fullscreen?reel_id=archiveDay%3A17&feeditem_id=5_6&x=True"), Some(("archiveDay:17".into(), "5_6".into())));
        assert_eq!(story_destination("comments_v2?media_id=1"), None);
    }

    #[test]
    fn activity_and_suggestions_parse() {
        let a = json!({"data":{"xdt_activity_inbox":{"new_stories":[],"old_stories":[
            {"pk":"n1","args":{"profile_name":"liim_tut","profile_image":"p","text":"liim_tut started following you.","timestamp":1761700000.5,"media":null,
                "inline_follow":{"user_info":{"username":"liim_tut"}},"users":[{"username":"liim_tut","friendship_status":{"following":false}}]}},
            {"pk":"n2","args":{"text":"We updated your settings.","timestamp":5,"users":[]}}]}}});
        let rows = parse_activity(&a);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].username.as_str(), rows[0].following, rows[0].timestamp, rows[0].is_new), ("liim_tut", Some(false), 1761700000, false));
        assert_eq!(rows[1].following, None);
        let sg = json!({"data":{"ayml":{"groups":[{"items":[
            {"social_context":"Followed by a","social_context_facepile_users":[{"profile_pic_url":"f"}],"user":{"pk":"1","username":"x","full_name":"X","profile_pic_url":"p","friendship_status":{"following":false}}},
            {"social_context":"","user":{"pk":"2","username":"already","friendship_status":{"following":true}}}]}]}}});
        let s = parse_suggested(&sg);
        assert_eq!(s.len(), 1, "people you already follow are dropped");
        assert_eq!((s[0].username.as_str(), s[0].context.as_str(), s[0].facepile_urls.len()), ("x", "Followed by a", 1));
    }

    #[test]
    fn inbox_and_messages_parse() {
        let inbox = json!({"data":{"get_slide_mailbox_for_iris_subscription":{"threads_by_folder":{
            "edges":[{"node":{"id":"fb1","as_ig_direct_thread":{"thread_key":"k1","thread_title":"T","users":[{"username":"a"}],"last_activity_timestamp_ms":"1700","marked_as_unread":true,"is_muted":false,"viewer":{"interop_messaging_user_fbid":"v9"}}}}],
            "page_info":{"has_next_page":false,"end_cursor":"z"}}}}});
        let p = parse_inbox(&inbox);
        assert_eq!(p.items[0], InboxThread { id: "fb1".into(), thread_key: "k1".into(), title: "T".into(), usernames: vec!["a".into()], avatar_urls: vec![String::new()], user_ids: vec![String::new()], last_activity_ms: 1700, unread: true, muted: false, viewer_fbid: "v9".into(), last_message: None, reaction_preview: None, is_group: false, pinned: false, viewer_read_ms: 0, seen_by_others_ms: 0, image_url: String::new(), nicknames: vec![String::new()], viewer_nickname: String::new(), user_fbids: vec![String::new()], thread_id: String::new() });
        // `has_next_page: false` isn't trusted (older chats load anyway): the cursor is kept.
        assert_eq!(p.next_cursor.as_deref(), Some("z"));
        let msgs = json!({"data":{"x":{"slide_messages":{"edges":[{"node":{"message_id":"m1","sender_fbid":"s","text_body":"yo","timestamp_ms":"9"}}]}}}});
        assert_eq!(parse_messages(&msgs), vec![DirectMessage { id: "m1".into(), sender_fbid: "s".into(), text: Some("yo".into()), timestamp_ms: 9, ..Default::default() }]);
    }

    #[test]
    fn dm_shares_stickers_and_view_once_parse() {
        let msgs = json!({"slide_messages":{"edges":[
            {"node":{"id":"s","content_type":"MESSAGE_INLINE_SHARE","timestamp_ms":1,"content":{"__typename":"SlideMessageXMAContent","xma_text_body":"cap",
                "xma":{"header_title_text":"ann","target_id":"123","target_url":"https://www.instagram.com/reel/X/","header_icon":{"url":"a"},
                "preview_image":{"url":"p","width":9,"height":16,"preview_image_decoration_type":"REEL"}}}}},
            {"node":{"id":"g","content_type":"INSTAGRAM_MESSAGING_ANIMATED_IMAGE","timestamp_ms":2,"content":{"animated_media":[{"preview_cdn_url":"gif","preview_width":100,"preview_height":100,"is_sticker":true}]}}},
            {"node":{"id":"r","content_type":"RAVEN_IMAGE","timestamp_ms":3,"content":{"__typename":"SlideMessageRavenImageContent","view_mode":1}}}]}});
        let m = parse_messages(&msgs);
        let sh = m[0].share.clone().unwrap();
        assert_eq!((sh.title.as_str(), sh.target_id.as_str(), sh.decoration.as_str(), sh.width, sh.text.as_str()), ("ann", "123", "REEL", 9, "cap"));
        assert!(m[1].sticker && m[1].media.as_ref().is_some_and(|x| x.url == "gif"));
        assert_eq!((m[2].view_once, m[0].view_once), (Some(true), None));
    }

    #[test]
    fn message_page_follows_end_cursor_until_empty() {
        let page = |edges: Value, more: bool| json!({"data":{"x":{"as_ig_direct_thread":{"slide_messages":{"edges":edges,"page_info":{"end_cursor":"c9","has_next_page":more}}}}}});
        let one = json!([{"node":{"id":"m","content_type":"TEXT","timestamp_ms":5,"content":{"__typename":"SlideMessageText","text_body":"hi"}}}]);
        // Instagram can say "no next page" while older messages exist: the cursor is followed anyway.
        let (m, next) = parse_messages_page(&page(one, false));
        assert_eq!((m.len(), next.as_deref()), (1, Some("c9")));
        assert_eq!(parse_messages_page(&page(json!([]), true)), (vec![], None), "an empty page is the start of the chat");
    }

    #[test]
    fn reaction_preview_wording() {
        assert_eq!(reaction_preview("Liked a message", false, false, None), "Liked your message");
        assert_eq!(reaction_preview("Reacted 💞 to a message", false, false, None), "Reacted 💞 to your message");
        assert_eq!(reaction_preview("Reacted ❤️ to a message", false, false, None), "Liked your message");
        assert_eq!(reaction_preview("Liked a message", false, true, Some("alex")), "alex liked your message");
        assert_eq!(reaction_preview("Reacted 😂 to a message", true, true, None), "You reacted 😂 to a message");
    }

    #[test]
    fn follow_request_detected() {
        assert!(follow_requested(&json!({"friendship_status":{"following":false,"outgoing_request":true}})));
        assert!(!follow_requested(&json!({"friendship_status":{"following":true,"outgoing_request":false}})));
    }

    #[test]
    fn uploads_and_gifs_parse() {
        assert_eq!(parse_upload(r#"for (;;);{"payload":{"metadata":[{"image_id":12345,"filename":"a.jpg"}]}}"#), Ok("12345".into()));
        assert_eq!(parse_upload(r#"for (;;);{"payload":{"metadata":{"0":{"audio_id":"77"}}}}"#), Ok("77".into()));
        assert!(parse_upload(r#"for (;;);{"error":1,"errorSummary":"nope"}"#).is_err());
        let v = json!({"data":{"xig_igd_stickers_query":{"sections":{"edges":[{"node":{"stickers":{"edges":[{"node":{"id":"g1","alt_text":"cat","animated_info":{"mp4":{"url":"https://cdn.fbsbx.com/x.mp4","width":200,"height":150}}}}]}}}]}}}});
        let g = parse_gifs(&v);
        assert_eq!((g[0].id.as_str(), g[0].width, g[0].alt.as_str()), ("g1", 200, "cat"));
        let st = json!({"data":{"xig_igd_stickers_query":{"sections":{"edges":[{"node":{"stickers":{"edges":[{"node":{"id":"s1","animated_info":{"webp":{"url":"https://cdn.fbsbx.com/s.webp","width":120,"height":120}}}}]}}}]}}}});
        assert_eq!(parse_gifs(&st)[0].webp_url, "https://cdn.fbsbx.com/s.webp");
    }

    #[test]
    fn media_collected_from_any_shape() {
        let m = |id: &str| json!({"id": id, "pk": "1", "image_versions2": {"candidates": [{"url": "u", "width": 1, "height": 1}]}});
        let v = json!([{"layout_content": {"fill_items": [{"media": m("a")}, {"media": m("b")}], "one_by_two_item": {"clips": {"items": [{"media": m("a")}]}}}}]);
        let ids: Vec<String> = collect_media(&v).into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn music_search_parses_and_note_vars_carry_the_track() {
        let v = json!({"data":{"xfb_ig_audio_search":{"alacorn_session_id":"al-1","items":[
            {"metadata":{},"track":{"audio_asset_id":"11","audio_cluster_id":"22","cover_artwork_uri":"c","display_artist":"Daft Punk","duration_in_ms":240000,"highlight_start_times_in_ms":[45000,90000],"id":"t","is_explicit":false,"title":"One More Time","web_30s_preview_download_url":"p"}},
            {"metadata":{},"track":{"title":"no ids"}}]}}});
        let (session, tracks) = parse_music_search(&v);
        assert_eq!(session, "al-1");
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.start_ms, t.duration_ms), ("One More Time", "Daft Punk", 45000, 240000));
        let vars = note_vars("hi", Some((t, "al-1", "br-1")));
        let info = &vars["input"]["additional_params"]["note_create_params"];
        assert_eq!(info["note_style"], 1);
        assert_eq!(info["note_create_info"]["music_note_create_info"]["audio_cluster_id"], "22");
        assert_eq!(info["note_create_info"]["music_note_create_info"]["start_time"], 45000);
        assert_eq!(info["note_create_info"]["music_note_create_info"]["duration"], 30000);
        assert_eq!(vars["input"]["inbox_tray_item_type"], "note");
        let plain = note_vars("hi", None);
        assert_eq!(plain["input"]["additional_params"]["note_create_params"]["note_style"], 0);
        assert!(plain["input"]["additional_params"]["note_create_params"]["note_create_info"].is_null());
    }

    #[test]
    fn profile_has_mutual_count_and_mutuals_parse() {
        let v = json!({"data":{"user":{"pk":"7","username":"a","mutual_followers_count":5}}});
        assert_eq!(parse_profile(&v).unwrap().mutual_count, 5);
        let m = json!({"users":[{"pk":"1","username":"x","full_name":"X","profile_pic_url":"p"},{"pk":"2","username":"y","full_name":"","profile_pic_url":"q"}],"big_list":false});
        assert_eq!(parse_follow_page(&m).items.iter().map(|u| u.username.as_str()).collect::<Vec<_>>(), ["x", "y"]);
    }

    #[test]
    fn notes_parse() {
        let tray = |n: Value| json!({"data":{"xdt_get_inbox_tray_items":{"inbox_tray_items":[{"note_dict":n}]}}});
        assert_eq!(parse_note(&tray(json!({"text":" hi "}))).as_deref(), Some("hi"));
        let music = json!({"text":"","note_response_info":{"music_note_response_info":{"music_info":{"music_asset_info":{"title":"Song","display_artist":"Band"}}}}});
        assert_eq!(parse_note(&tray(music)).as_deref(), Some("\u{266B} Song · Band"));
        assert_eq!(parse_note(&tray(Value::Null)), None);
        assert_eq!(parse_note(&json!({"data":{"xdt_get_inbox_tray_items":{"inbox_tray_items":[]}}})), None);
    }

    #[test]
    fn dm_attachments_reactions_and_receipts_parse() {
        let msgs = json!({"slide_messages":{"edges":[
            {"node":{"id":"a","content_type":"IMAGES","text_body":"","timestamp_ms":"1","content":{"__typename":"SlideMessageImageContent","attachments":[{"preview_cdn_url":"img","preview_width":"640","preview_height":480}]},
                "reactions":[{"reaction":"❤","sender_fbid":"x"}],"sender":{"user_dict":{"username":"bob","profile_pic_url":"p","id":"7"}}}},
            {"node":{"id":"b","content_type":"VIDEOS","timestamp_ms":2,"content":{"videos":[{"preview_cdn_url":"still","preview_width":9,"preview_height":16}]}}},
            {"node":{"id":"c","content_type":"AUDIOS","timestamp_ms":3,"igd_snippet":"Voice message","content":{"audio_attachments":[{"playable_duration_ms":"4200"}]}}},
            {"node":{"id":"d","content_type":"REACTION_LOG_XMAT","timestamp_ms":4,"content":{"__typename":"SlideMessageAdminText","is_reaction_action_log":true}}}]}});
        let m = parse_messages(&msgs);
        assert_eq!(m[0].media, Some(DmMedia { url: "img".into(), width: 640, height: 480, video: false, video_url: None, fbid: String::new(), animated: None }));
        assert_eq!((m[0].text.as_deref(), m[0].reactions.clone(), m[0].sender_username.as_str()), (None, vec![("❤".to_owned(), "x".to_owned())], "bob"));
        assert!(m[1].media.as_ref().is_some_and(|x| x.video && x.url == "still"));
        assert_eq!((m[2].audio_ms, m[2].snippet.as_str()), (Some(4200), "Voice message"));
        assert!(m[3].log && !m[0].log);

        let inbox = json!({"data":{"get_slide_mailbox_for_iris_subscription":{"threads_by_folder":{"edges":[{"node":{"id":"t","as_ig_direct_thread":{
            "is_group":true,"viewer":{"interop_messaging_user_fbid":"me"},
            "slide_read_receipts":[{"participant_fbid":"me","watermark_timestamp_ms":"99"},{"participant_fbid":"o","watermark_timestamp_ms":"50"}]}}}]}}}});
        let t = &parse_inbox(&inbox).items[0];
        assert_eq!((t.is_group, t.seen_by_others_ms), (true, 50));
    }

    #[test]
    fn carousel_slides_and_verified() {
        let m = json!({"id":"1_2","pk":"1","media_type":8,"carousel_media_count":2,"user":{"pk":"9","username":"u","is_verified":true},
            "carousel_media":[
                {"image_versions2":{"candidates":[{"url":"a-sq","width":1080,"height":1080},{"url":"a","width":1080,"height":1350}]}},
                {"image_versions2":{"candidates":[{"url":"b-small","width":320,"height":400},{"url":"b","width":1080,"height":1350}]}}]});
        let p = parse_post(&m).unwrap();
        assert!(p.is_verified);
        assert_eq!(p.slides.iter().map(|i| i.url.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(p.image.as_ref().map(|i| i.url.as_str()), Some("a"));
        // The square crop is a different shape, so only same-shape sizes are offered as smaller.
        assert!(p.slides[0].smaller.is_empty());
        assert_eq!(p.slides[1].smaller, [(320, 400, "b-small".to_owned())]);
        let single = parse_post(&json!({"id":"3","image_versions2":{"candidates":[{"url":"x","width":10,"height":10}]}})).unwrap();
        assert!(single.slides.is_empty() && !single.is_verified && single.image.is_some());
    }

    #[test]
    fn user_lists_parse_in_any_wrapper() {
        let flat = json!({"data":{"xdt_api__v1__media__likers":{"users":[{"pk":"1","username":"a","full_name":"A","profile_pic_url":"p","is_verified":true,"friendship_status":{"following":true}},{"pk":"2","username":"b"}]}}});
        let l = parse_user_list(&flat);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], UserRef { pk: "1".into(), username: "a".into(), full_name: "A".into(), avatar_url: "p".into(), is_verified: true, you_follow: Some(true) });
        assert_eq!(l[1].you_follow, None, "unknown when the response doesn't say");
        let edges = json!({"data":{"x":{"count":2,"edges":[{"node":{"id":"7","username":"c"}}],"page_info":{}}}});
        assert_eq!(parse_user_list(&edges)[0].pk, "7");
        assert!(parse_user_list(&json!({"data":{"x":{"edges":[]}}})).is_empty());
    }

    #[test]
    fn search_keeps_users_in_position_order() {
        let v = json!({"data":{"xdt_api__v1__fbsearch__topsearch_connection":{"hashtags":[{"position":0,"hashtag":{"name":"h"}}],"users":[
            {"position":3,"user":{"pk":"2","username":"second"}},{"position":1,"user":{"pk":"1","username":"first","is_verified":true}},{"position":4,"user":{}}]}}});
        let u = parse_search(&v);
        assert_eq!(u.iter().map(|x| x.username.as_str()).collect::<Vec<_>>(), ["first", "second"]);
        assert!(u[0].is_verified);
    }

    #[test]
    fn created_comment_and_thread_ids_parse() {
        let v = json!({"data":{"xig_comment_create":{"comment":{"pk":"c9","text":"nice","created_at":1700,"user":{"id":"5","username":"me","profile_pic_url":"p","is_verified":false}}}}});
        let c = parse_created_comment(&v).unwrap();
        assert_eq!((c.id.as_str(), c.text.as_str(), c.user_id.as_str(), c.created_at), ("c9", "nice", "5", 1700));
        assert!(parse_created_comment(&json!({"data":{"xig_comment_create":null}})).is_none());
        let inbox = json!({"data":{"get_slide_mailbox_for_iris_subscription":{"threads_by_folder":{"edges":[
            {"node":{"id":"fb1","as_ig_direct_thread":{"thread_id":"t1"}}},{"node":{"id":"fb2","as_ig_direct_thread":{}}}]}}}});
        assert_eq!(parse_thread_ids(&inbox), vec![("fb1".to_owned(), "t1".to_owned())]);
    }

    #[test]
    fn offline_threading_ids_carry_the_time() {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let id: u64 = offline_threading_id().parse().unwrap();
        assert!(id < 1 << 63);
        assert!((id >> 22).abs_diff(ms) < 5_000);
    }
}
