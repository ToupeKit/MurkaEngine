<p align="center">
  <img src="docs/images/murkaengine-icon.png" width="160" alt="MurkaEngine icon">
</p>

<h1 align="center">MurkaEngine</h1>

<p align="center">A 2D game engine and editor for Android, written in Rust.</p>

- **MurkaPL**, the engine's own scripting language (`.murka` / `.mpl`), compiled to bytecode.
- **Box2D v3** physics, **OpenGL ES 3.0** rendering.
- Godot-style scene tree with scenes in `.mscn` files.
- Material Design 3 editor that runs on the phone and exports games to APK.
- Desktop runner for testing games on a PC.

## Documentation

Two versions in three languages: **full** (everything explained in detail, for beginners) and
**compact** (short and clear, a quick guide and cheat sheet).

| | Full | Compact |
|---|---|---|
| 🇬🇧 English | [Full manual](docs/manual/en/full.md) | [Compact manual](docs/manual/en/compact.md) |
| 🇷🇺 Русский | [Полное руководство](docs/manual/ru/full.md) | [Краткое руководство](docs/manual/ru/compact.md) |
| 🇺🇦 Українська | [Повний посібник](docs/manual/uk/full.md) | [Стислий посібник](docs/manual/uk/compact.md) |

## Commit history note

On 2026-12-12, before the repository was made public, the author and committer email of every
commit was replaced with the GitHub no-reply address
(`208387772+ToupeKit@users.noreply.github.com`). Nothing else changed: the files, messages, names,
dates and order of all commits are the same as before; only the commit hashes are new.

## License

GPLv3 with additional terms (see [`LICENSE`](LICENSE) and
[`LICENSE-ADDITIONAL-TERMS.md`](LICENSE-ADDITIONAL-TERMS.md)). Games made with MurkaEngine can be
released under any license, including closed-source commercial games. Forks must clearly say they
are forks of MurkaEngine.
