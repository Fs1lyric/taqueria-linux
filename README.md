<div align="center">

<br/>

<img src=".github/assets/logo.png" alt="taqueria" width="140" />

# taqueria

**instagram for windows, drawn natively. feed, reels, stories, dms n calls in a window that stays out of ur games way**

<br/>

![Windows](https://img.shields.io/badge/windows-10%20·%2011-2b2a28?style=flat-square&labelColor=121110)
![Rust](https://img.shields.io/badge/rust-1.100-b5651d?style=flat-square&labelColor=121110&logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/ui-gpui-6e6259?style=flat-square&labelColor=121110)
![Memory](https://img.shields.io/badge/memory-15%20to%2060%20MB-3fb950?style=flat-square&labelColor=121110)
![No Electron](https://img.shields.io/badge/electron-none-e8406c?style=flat-square&labelColor=121110)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/taqueria/)

[![Download](https://img.shields.io/badge/download-taqueria--setup.exe-f3ede2?style=for-the-badge&labelColor=161412)](https://github.com/3otxe/taqueria/releases/latest) [![Ko-fi](https://img.shields.io/badge/buy%20me%20a%20coffee-ko--fi-ff5e5b?style=for-the-badge&labelColor=161412&logo=kofi&logoColor=white)](https://ko-fi.com/3otxe)

if taqueria saves ur ram a star helps more ppl find it

[website](https://taqueria.fly.dev) · [download](https://github.com/3otxe/taqueria/releases/latest) · [preview](#preview) · [features](#features) · [getting started](#getting-started) · [how it works](#how-it-works) · [keys](#keys) · [disclaimer](#disclaimer)

<br/>

<img src=".github/assets/home.png" alt="taqueria home feed" width="100%" />

</div>

> [!IMPORTANT]
> taqueria isnt made by instagram or meta n they dont endorse it. it hits the same web endpoints instagram.com uses, with ur own session. thats against instagrams terms so ur account can get restricted. read the [disclaimer](#disclaimer) before u sign in

---

## preview

<div align="center">
  <img src=".github/assets/dms.png" alt="Direct messages" width="100%" />
</div>

---

## why

instagram on a pc means a browser tab. a browser tab means a few hundred mb n ur fan spinning up next to ur game. i wanted the app not the tab. something that opens instantly, sits in the tray, rings when someone calls n never takes ram ur game needs

so taqueria is rust drawn on the gpu with [gpui](https://www.gpui.rs). no electron, no html on screen. counted the way task manager counts it, every helper process included:

| | memory |
|---|---|
| idle in the tray | ~15 mb |
| scrolling n chatting | 50 to 60 mb |
| the ceiling, video calls n startup included | never above 250 mb |

---

<div align="center">

<h2><a id="features"></a>features</h2>

<table>
  <tr>
    <td width="50%" valign="top">

#### feed n reels
- home feed with the stories tray, carousels n videos that autoplay n pause as u scroll
- reels one at a time with sound, comments next to them
- stories with the next ppl peeking in at the sides. reply, like, highlights
- explore grid, search, hashtags n places
- like, save, comment, repost n share show up instantly. if instagram says no they roll back n the toast has a retry button
- gif n sticker comments play right in the thread
- profiles keep loading as u scroll: posts, reposts, tagged
- ur stories archive, n u can make new highlights out of it
- calm feed if u want it: only photos from ppl u follow, no reels, no suggestions

#### messages
- inbox, requests n group chats with the right group photos
- text, photos, videos, voice notes, gifs n stickers. paste images straight in
- reactions, replies, edits, unsend. clicking a quote jumps to the message it answers
- replies to ur stories n reposts show what they replied to, like the phone app
- chats open instantly cuz hovering one loads it before u click
- offline? it waits. messages n likes go out by themselves when ur back
- drag a photo onto a chat to send it
- notes with their music, n u can post ur own
- windows notifications u can reply to without opening the app

    </td>
    <td width="50%" valign="top">

#### calls
- voice, video n group calls, in n out, on instagrams own calling
- a call panel above the chat. tiles shaped like each camera n a green ring on whoevers talking
- rings like a phone with windows call notification, even from the tray
- in game hotkey: <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>M</kbd> mutes while ur game has focus
- push to talk on any key or mouse button
- screen share in video calls, n a mic, camera n speaker picker
- pop the call out into a small window that stays on top
- call history in the chat like the phone app shows it

#### made for a gaming pc
- under 250 mb always. a watchdog trims caches before it gets close
- game mode: while a fullscreen game runs theres no popups n background checks slow down. calls still ring
- unread badge on the taskbar, n the icon flashes when a message lands
- jump list: right click the taskbar icon for home, messages, notifications or a new message
- tray icon, starts with windows, closes to tray, updates itself
- pick where the cache lives so it can sit on whatever drive has room
- system or custom accent, light, dark or follow windows
- every animation is a spring n they respect windows animation effects setting
- keyboard first: palette, j n k thru the feed, shortcuts for everything

    </td>
  </tr>
</table>

</div>

---

## getting started

### install

grab `taqueria-setup.exe` from the [latest release](https://github.com/3otxe/taqueria/releases/latest) n run it. no admin needed. it installs for ur user only, adds taqueria to the start menu n opens it. to remove it uninstall it from settings, apps like anything else. it asks if u wanna keep ur sign ins

taqueria needs microsofts webview2 runtime. windows 11 already has it. on windows 10 the setup tells u if its missing

### from source

#### what u need

- windows 10 or 11, x64
- the msvc toolchain (visual studio build tools)
- rust. the exact version is pinned in `rust-toolchain.toml` n rustup grabs it on the first build

#### run it

```powershell
git clone https://github.com/3otxe/taqueria.git
cd taqueria
cargo run --release -p app
```

the first launch walks u thru signing in with instagrams real login page, adding more accounts n picking the one taqueria opens on. after that it remembers u. each account gets its own sealed session. u can replay the walkthrough anytime from more

#### build the installer

```powershell
cargo build --release -p app
cargo build --release -p setup
```

build the app first cuz the installer carries it inside. u get `target\release\taqueria-setup.exe`

---

## how it works

```
taqueria/
├── crates/
│   ├── app/       # the window n every screen: feed, reels, stories, profile, messages, calls
│   ├── ui/        # design system: tokens, type, icons, emoji, buttons. knows nothing about instagram
│   ├── motion/    # springs. interruptible, frame rate independent, honor reduced motion
│   ├── net/       # everything instagram: api calls, images, video, voice notes, toasts, tray, calls
│   ├── mock/      # shared data types n time formatting
│   └── setup/     # the one click installer n uninstaller
└── assets/        # fonts, icons, emoji
```

screens only ever talk to one trait, `DataSource`, so a screen never knows where its data comes from

**talking to instagram.** a hidden webview2 sits on a tiny page on instagram.com n makes same origin requests with ur cookies, same as the website. instagrams own web app never runs there so it costs almost nothing. images come straight from the cdn n video plays thru windows own media player

**new messages.** a second hidden page keeps instagrams chat socket open so a message or a call shows up the second its sent

**calls.** taqueria doesnt rebuild metas calling. instagrams own call page runs hidden n does the audio, video n encryption. taqueria drives it, draws the whole call ui itself n copies small video frames across. the call page closes the moment u hang up

**memory.** caches have a budget n frames get freed the moment theyre replaced. a watchdog reads the real total every 10 seconds n trims past 220 mb. in the first minute it checks every 2 seconds n trims past 180 mb, cuz startup is when instagrams hidden pages load n it climbs the fastest

---

<a id="keys"></a>

## keys

| key | does |
|---|---|
| <kbd>Ctrl</kbd> <kbd>K</kbd> | command palette |
| <kbd>/</kbd> | search |
| <kbd>N</kbd> | notifications |
| <kbd>J</kbd> <kbd>K</kbd> | next, previous post |
| <kbd>L</kbd> · <kbd>S</kbd> | like · save |
| <kbd>Ctrl</kbd> <kbd>R</kbd> · <kbd>F5</kbd> | refresh the feed |
| <kbd>Ctrl</kbd> <kbd>+</kbd> <kbd>-</kbd> <kbd>0</kbd> | zoom |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>L</kbd> | light, dark |
| <kbd>Alt</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | previous, next chat |
| <kbd>Alt</kbd> <kbd>R</kbd> · <kbd>L</kbd> · <kbd>F</kbd> | reply to · heart · forward the last message |
| <kbd>Alt</kbd> <kbd>E</kbd> | edit ur last message |
| <kbd>Ctrl</kbd> <kbd>N</kbd> | new message |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>M</kbd> | in a call: mute, even in a game |
| <kbd>Shift</kbd> <kbd>?</kbd> · <kbd>F1</kbd> | every shortcut |
| <kbd>Esc</kbd> | close whatevers open |

---

## known rough edges

- gpui cant scale or rotate elements so a few grow animations resize instead
- the bundled apple emoji are fine for a personal build but apples license doesnt let u ship them. swap them out before u distribute anything
- calls in end to end encrypted chats are untested n group calls only got light testing
- screen share picks ur whole screen automatically n only matches windows english screen names
- tests cover the parsers n springs, not the screens

---

<div align="center">

<h2><a id="disclaimer"></a>disclaimer</h2>

taqueria is an independent unofficial client. its **not** associated with instagram, meta platforms or any of their products

it doesnt host or store anyones content. it shows what ur own account can already see on instagram.com using the same private web endpoints the website uses. thats against instagrams terms of use n instagram can restrict accounts that use it. **u use it at ur own risk**

</div>

---

## license

mit, see [LICENSE.md](LICENSE.md)

<div align="center">

<br/>

**if taqueria earned a spot in ur tray [leave a star](https://github.com/3otxe/taqueria)**

</div>
