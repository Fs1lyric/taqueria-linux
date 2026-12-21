# contributing

prs n issues r welcome

## before u open an issue

update first, the app updates itself n ur bug might already be fixed. search the open issues so it doesnt get split in two. n blur other peoples usernames, dms n faces in screenshots

## building

u need windows 10 or 11 x64, the msvc build tools n rustup. the rust version is pinned in `rust-toolchain.toml`

```powershell
cargo build --release -p app
cargo build --release -p setup
```

build release only. debug builds of gpui ate like 30 gb of disk on my machine

`cargo test --release` covers the parsers n springs. ui changes get checked by running the app

## how the code works

- the whole thing stays under 250 mb, app plus every webview2 process, counted the way task manager counts it. if ur change caches something it needs a budget n has to get trimmed
- no electron n no html on screen. webview2 only talks to instagram in the background
- every animation is a spring n follows windows animation effects
- screens only talk to `DataSource`, never to `net` directly
- no real names in code, tests, commits or screenshots, make people up
- dont add a dependency for a few lines

## prs

one thing per pr. say what changed from the users side n how u checked it. theres no rustfmt config so match the formatting around ur change. no binaries, releases get built by github actions from a tag
