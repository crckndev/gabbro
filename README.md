<p align="center"><img src="assets/icons/app/icon.svg" width="96" alt=""></p>
<h1 align="center">Gabbro</h1>
<p align="center">A light desktop chat client for Discord, written in Rust. No web browser inside.</p>

**Not made by, linked to or endorsed by Discord.** Discord is a trademark of Discord Inc. Its terms don't allow
unofficial clients, and accounts have been banned for using them. Use this at your own risk, on an account you can lose.

## What it does

Servers, direct messages, friends, voice and video calls, and screen sharing up to 1440p. On our Windows test PC,
sharing a 1080p 60 fps screen in a pretend call took 1.6% of the processor and 67 MB of memory.

Plugins are built in: a message logger, a call timer, translate and more, each with a switch in Settings. The newest is
**FunText**. Start a message with one of these and it goes out that way:

| You type | They see |
| --- | --- |
| `;mock hello there` | hElLo ThErE |
| `;tiny hello there` | ʜᴇʟʟᴏ ᴛʜᴇʀᴇ |
| `;wide hello there` | ｈｅｌｌｏ　ｔｈｅｒｅ |
| `;fancy hello there` | 𝓱𝓮𝓵𝓵𝓸 𝓽𝓱𝓮𝓻𝓮 |
| `;bubble hello there` | ⓗⓔⓛⓛⓞ ⓣⓗⓔⓡⓔ |
| `;flip hello there` | ǝɹǝɥʇ ollǝɥ |
| `;clap hello there` | hello 👏 there |
| `;leet hello there` | h3ll0 7h3r3 |
| `;reverse hello there` | ereht olleh |
| `;space hello there` | h e l l o   t h e r e |
| `;spoiler hello there` | every letter hidden until it's clicked |

**QuickRoll** throws for you: `;roll 2d20+3`, `;coin`, or `;8ball will I win?`.

**TextFaces** draws faces anywhere in a message: `;shrug`, `;lenny`, `;tableflip`, `;unflip`, `;disapprove`, `;bear`,
`;cry`, `;happy`, `;fight`, `;sparkle`, `;sunglasses` and `;sleepy`.

**Countdown** sends a timer that counts down for everyone: `;in 10m pizza`, `;in 1h30m movie night`, `;in 3d holiday`.

## Download (Windows)

Get the zip from [Releases](https://github.com/crckndev/gabbro/releases/latest), unzip the whole folder and start
`gabbro.exe`. It needs 64-bit Windows and a processor with AVX2 (most PCs since about 2015). Windows may warn about
it, because the program isn't signed.

From 0.5.2 on it updates itself as it starts; Settings, About turns that off.

## Build it (Windows)

You need Rust, Visual Studio's C++ tools and LLVM. `docs/building.md` has the details.

```
cargo build --release
```

The programs are `target/release/gabbro.exe` and `yapfast-plugins.exe`. Keep them side by side.

## Credit and licence

Gabbro is a changed version of [Yapfast](https://github.com/yapfast/yapfast), changed in December 2026: a new look,
free fonts and icons, and reworked calls and screen sharing. Both are under the [GNU GPL v3](LICENSE) or later.

Fonts: Hanken Grotesk and Red Hat Mono (SIL Open Font License), sized for this app. Emoji: Twemoji (CC BY 4.0).
Icons: see [icons.md](docs/third-party/icons.md) and [icons-more.md](docs/third-party/icons-more.md).
Licence texts are in `assets/licenses`.
