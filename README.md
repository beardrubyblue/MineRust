# MineRust

[![Rust checks on Windows and Linux](https://github.com/beardrubyblue/MineRust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/beardrubyblue/MineRust/actions/workflows/ci.yml)

MineRust is a standalone Rust launcher for **vanilla Minecraft Java Edition on Windows x64**. Pick an official release, choose a memory limit, and let the launcher select the required Java runtime. Each release has its own game directory and saves. The first target is **1.21.1 with Java 21**.

**Development preview.** We verified Microsoft session restoration, ownership checks, a Minecraft 1.21.1 launch and a single-player world save on Windows x64 with a licensed account. Playing requires a personal Microsoft account with a Java Edition entitlement.

![MineRust on Windows with Minecraft 1.21.1 and a 4 GB memory limit](docs/launcher.png)

## Install on Windows x64

**[Download the latest MineRust installer for Windows x64](https://github.com/beardrubyblue/MineRust/releases/latest/download/MineRust-windows-x86_64.exe)**

Starting with **v0.1.1**, download `MineRust-windows-x86_64.exe` from [GitHub Releases](https://github.com/beardrubyblue/MineRust/releases) and run the Russian setup wizard. It installs MineRust for the current Windows user in `%LOCALAPPDATA%\Programs\MineRust`. The Start menu shortcut is included. You can also choose a desktop shortcut. The package is unsigned.

Open **MineRust** from either shortcut. Launching again brings the existing window forward. The original v0.1.0 download was a portable executable. Close that version before your first installation. Your profile, settings, worlds, Java and cached game files stay in `%LOCALAPPDATA%\MineRust`.

To remove the launcher, open **Settings → Apps → Installed apps → MineRust → Uninstall**. This removes program files and shortcuts and preserves game data and the saved session. To remove the saved sign-in, sign out in MineRust first.

### Build from source

Install [Rust stable](https://rustup.rs/) with the Windows MSVC toolchain and [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload. Run these commands in PowerShell.

```powershell
git clone https://github.com/beardrubyblue/MineRust.git
cd MineRust
cargo run --locked --release -p minerust-launcher
```

The development executable is `target\release\minerust-launcher.exe`. To package it, run `.\packaging\windows\build.ps1`. The script downloads the pinned portable NSIS compiler into `target\tools`, verifies its SHA-256 and creates `target\installer\MineRust-windows-x86_64.exe`. You can supply an existing NSIS 3.13 ZIP with `-NsisArchive`.

### Launcher updates

On Windows x64, MineRust checks [GitHub Releases](https://github.com/beardrubyblue/MineRust/releases) in the background when the window opens. You can also use **Настройки → Проверить обновления** (Settings → Check for updates). An empty release list or a failed check leaves the game controls available.

1. Select **Обновить** (Update) in the upper right to download a newer stable build. Starting with launcher 0.1.1, the button beside the progress bar pauses or resumes this transfer independently of a game installation. Use × to cancel the update.
2. Select **Перезапустить** (Restart) when you are ready. Finish any running game or installation and save or discard any edits in Settings first. Closing the window does not install an update.

[Preview the update prompt](docs/update.png) with a simulated release. On v0.1.0, complete the setup wizard once after restarting. From v0.1.1 onward, the [updater](apps/launcher/src/updates.rs) verifies the package, silently extracts and verifies the new launcher, then replaces it in place. The previous executable stays in `.minerust-rollback` beside the launcher. The [release guide](docs/updates.md) covers publishing, checks and recovery.

On the **Игра** (Play) tab, open **Версия игры** (Game version) and type a release number. The current release appears first until you start typing. Use the arrow keys to navigate, Enter to select, or Esc to close the list. The launcher remembers your selection. Click the refresh icon next to the search field in the [version picker](docs/version-picker.png) to fetch the latest list from Mojang.

Starting with v0.1.6, click any installed release under **Версии → Мои версии** (Versions → My versions) to select it. **Добавить версию** (Add version) opens the searchable catalog. Select a release and click **Установить** (Install) to download it. After sign-in, click your skin's head in the upper right to open your profile.

### Launcher settings

[MineRust v0.1.5](https://github.com/beardrubyblue/MineRust/releases/tag/v0.1.5) can unload its window while Minecraft is running and bring it back when the game exits. See the [release notes](docs/releases/v0.1.5.md) for measurements and recovery behavior.

Preview [automatic memory](docs/memory.png), the [Java manager](docs/java-manager.png) and [window behavior](docs/behavior.png) with sample data.

- **Память** (Memory) shows physical memory, currently available memory and the Java heap limit. New profiles use an automatic limit of 1–8 GiB. MineRust recalculates it immediately before starting the game. Existing profiles keep their previous manual limit. Turn off automatic mode to set 1–16 GiB. Windows and Java also need memory outside the heap.
- Open **Настройки → Менеджер Java** (Settings → Java manager) to choose a runtime. Quick discovery checks Java environment variables, PATH, the JavaSoft registry, common installation folders and MineRust's own runtimes. If no compatible system Java is available, automatic mode uses the official Mojang runtime for the selected game.
- **Поведение окна** (Window behavior) controls minimizing, automatic return, the notification area and window placement. With **Сворачивать при запуске игры** and **Экономить память во время игры** enabled, the launcher closes its interface when the game responds. Open the MineRust shortcut to see the running game. Turn off memory saving to keep the minimized window available on the taskbar.

Select **Быстрый поиск** (Quick search) to refresh the system and MineRust locations. **Поиск на ПК** (Search this PC) checks common launcher folders first, then scans the remaining accessible local directories in parallel. You can select a result while the search is running or stop it and keep the results already found. Discovery works offline, requires no administrator privileges or background index, and never executes a candidate.

The drive scan can also list Java from Prism and other launchers. These results are for **manual selection only**. MineRust leaves other launchers' files untouched.

In v0.1.3, select a Java major such as **Java 17** or **Java 21**, then choose **Выбрать** (Select) beside a compatible x64 runtime or **Указать путь** (Enter path) to type the full path to `java.exe`. Select **Сохранить** (Save). Minecraft 1.20.1 and 1.21.1 will remember their Java 17 and 21 choices independently. **Выбирать автоматически** (Choose automatically) clears only the selected major. **Проверить Java** (Check Java) runs the selected executable to verify its version and architecture. Only choose executables you trust.

Expand **Java от Mojang** to install or repair Java 17, Java 21 or the runtime required by your selected release. These actions verify files in the MineRust runtime directory and leave the current game and Java selection unchanged.

### Check game files

Open **Версии** (Versions) and click the **Проверить файлы** (Check files) shield beside a release. The check leaves the current selection unchanged and shows the result in the status bar. It also records Java, memory, catalog connectivity and sign-in issues in **Журнал событий** (Event log). It reads Java metadata without executing the program.

To check files and disk requirements from the repository root, run this command.

```powershell
cargo run --locked -p minerust-launcher -- plan 1.21.1
```

Both checks read Mojang's manifests over the network and verify the local cache without installing Java or the game. Neither requires sign-in or a running server. The command also reports the required Java version and estimates disk usage based on the file system's allocation unit.

## Manage installed releases

The **Версии** (Versions) tab lists vanilla releases in MineRust's own data directory. It does not import, scan, or change installations managed by Prism or the official launcher. Use **Обновить список** (Refresh list) to rescan this directory, even when Mojang's catalog is unreachable.

[Preview the Versions tab](docs/versions.png) with two simulated installations and one damaged client.

| Action | Result |
| --- | --- |
| **Установить** (Install) | Installs the selected release and checks Java without starting the game. Installation and repair require the same Microsoft sign-in and ownership checks as Play. |
| **Продолжить** (Resume) | [Continues an interrupted installation](docs/resume.png) without starting the game. MineRust verifies existing files and downloads only missing or damaged files. |
| **Выбрать** (Select) | Makes the release active on both the Versions and Play tabs. |
| **Проверить файлы** (Check files) | Checks the release, its shared files and the managed runtime against Mojang's manifests. If files are missing or damaged, select the release and use **Восстановить** (Repair). |
| Folder icon | Opens that release's game directory, or its version directory before the first launch. |
| Trash icon | Asks for confirmation, then removes only the client JAR and installation record. Saves, screenshots, settings, shared libraries, assets and Java stay on disk. |

The local [installation record](apps/launcher/src/installations.rs) tracks completion and the expected client size. An older client file without a record is marked for verification. A full file check runs before each launch. MineRust locks the selected release during installation and while it monitors the game process.

## Launch and troubleshooting

MineRust checks the selected Java executable before downloading the client. Only runtimes managed by MineRust are installed or repaired. The download counter covers both Java and the game when a runtime download is required.

The [download panel](docs/download.png) shows bytes received, verified files, speed and estimated time remaining. You can switch between **Игра**, **Версии** and **Настройки** during installation. Version and launch settings stay locked while files are in use. **Пауза** (Pause) suspends an active transfer. **Продолжить** (Resume) continues it.

Transient network failures trigger automatic retries. Select **Повторить сейчас** (Retry now) to skip the wait. After closing MineRust, choose **Продолжить** under **Версии** for an interrupted game installation. MineRust keeps verified files and requests the remaining bytes of each incomplete file where supported. It restarts an individual file if the server declines the range or the resumed data fails verification.

If a complete file was left in staging, MineRust checks its size and checksum before reusing it. The download estimate accounts for that file, while the disk estimate allows space for a replacement. When an installation needs files, MineRust removes empty or expired partial downloads from its staging directory before measuring free space. Partial downloads expire after seven days. File checks leave installed game files and partial downloads untouched.

MineRust waits for a visible, responsive Java window before handing the session to its [Windows watcher](apps/launcher/watch/main.rs). Minecraft may still be loading the main menu. The version stays locked during play. If the watcher cannot start, the GUI keeps monitoring the same game and minimizes as usual.

MineRust releases the installation plan while the game runs and rebuilds it from the verified manifests after exit. For lower memory use, enable **Настройки → Поведение окна → Сворачивать при запуске игры**. This optional setting also lets MineRust discard the decoded background image before minimizing. The Java memory limit stays the same.

After 90 seconds without a responsive window, choose **Подождать** to wait another 90 seconds or **Остановить…** and **Завершить** to force the current launch to stop. Forced termination can lose unsaved changes. MineRust checks for the window again before stopping Java. It never stops a game on a timer.

If MineRust closes unexpectedly, reopen it. The launcher checks the saved process ID and creation time. If the same game is still open, MineRust waits for it to exit and prevents a duplicate launch. If an installation was interrupted, open **Версии** and choose **Продолжить**. MineRust checks the files before resuming the download.

Open **Журнал событий** (Event log) using the terminal icon beside the folder in the header, or **Журнал** after a failure. The [example report](docs/journal.png) shows a simulated memory allocation error. For Java or memory problems, use **К настройкам** to change the runtime or memory limit. For missing libraries, select **К версиям** and then **Проверить файлы**.

Opening the event log starts a background count of local MineRust files. The status bar shows total file sizes, worlds, cache, managed Java and free disk space. Saved worlds still count after removing a client. The scan skips links and marks incomplete totals if folders are inaccessible or the scan takes more than five seconds.

**Копировать** (Copy) puts a diagnostic summary and up to 100 recent events on the clipboard. Wait for the disk summary to include storage details. The report uses the launcher and game versions, Java requirements, memory settings, file checks and predefined error messages. It excludes paths, world names, account details, console output and launch arguments. Nothing is sent automatically.

**Открыть файл** (Open file) opens the local event log, which keeps one previous file and rotates at 128 KiB. If writing fails, the in-app report remains available. Minecraft manages its own logs separately.

## Microsoft sign-in and game ownership

The **Войти в Microsoft** (Sign in with Microsoft) and **Играть** (Play) buttons use the same [account flow](apps/launcher/src/auth.rs). Playing requires a personal Microsoft account with a Java Edition entitlement and a Minecraft profile.

1. MineRust opens the system browser for Microsoft sign-in using OAuth 2.0 authorization code flow with PKCE. The launcher never asks for a password. It checks the one-time `state` value on a temporary loopback listener.
2. The launcher exchanges the Microsoft token for Xbox Live and XSTS tokens, then requests a Minecraft Services session.
3. It checks the account's Java Edition entitlement and retrieves the profile before [installing and starting the game](apps/launcher/src/app.rs). If either check fails, the launch stops. There is no offline login mode.

The [sign-in panel](docs/sign-in.png) tracks six steps from Microsoft to the Minecraft profile. If a step fails, the launcher identifies it and offers a retry. An HTTP 403 at Minecraft Services does not reveal the outcome of an application review.

In v0.1.4, **Повторить вход** (Retry sign-in) retries a saved session after a network interruption. **Войти заново** (Sign in again) opens the browser when a new login is needed. Retrying from the error bar can resume the original install or play request. The launcher checks the files again and stops if the player profile changes. Signing in from the header starts a separate login.

Windows Credential Manager stores the refresh token. After a long install, MineRust [checks the session again](apps/launcher/src/app/launch.rs) before starting Java. With two minutes or less left, it attempts one refresh while keeping the verified installation locked. Automatic launch stops if the player profile changes or the new session is too short. Signing out removes the saved MineRust session. The [game process](apps/launcher/src/game.rs) receives a short-lived access token, so keep full Java command lines and sign-in callback URLs out of bug reports.

### Configuring a development build

The repository omits the project's local registration details. To test sign-in with your own approved desktop application, register `http://localhost` as a [mobile and desktop redirect URI](https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-app-registration) for personal Microsoft accounts. Set the public application ID before compiling.

```powershell
$env:MINERUST_CLIENT_ID = Read-Host "Application (client) ID"
cargo build --locked --release -p minerust-launcher
```

Use only the public client ID. This desktop flow requires no client secret. Players using a configured build can sign in directly.

## Downloads and local files

The [catalog](apps/launcher/src/catalog.rs) lists official releases from 1.19 onward. The MVP excludes snapshots, modpacks, and mod loaders. MineRust retries transient manifest failures up to twice. If a refresh fails, the current list stays available. After a restart without a connection, you can still select a release from the last saved list. Use **Повторить** (Retry) once the connection returns. The saved list contains only release numbers and dates. Installing, verifying, and playing require metadata from Mojang.

MineRust v0.1.4 [caches manifests](apps/launcher/src/download/manifest.rs) by checksum. It refreshes the game catalog at startup and fetches the Java index once per catalog refresh when a managed runtime is needed. A version switch cancels pending metadata requests. MineRust verifies cached JSON against the official parent manifest before reuse. An installation can reuse the verified asset index without fetching it twice.

The [downloader](apps/launcher/src/download.rs) checks each file's source, size, and manifest hash. It checks free space before downloading missing or damaged files. After a connection failure, it retries the affected file up to twice. Discarded bytes do not count toward progress.

If preferences are damaged, the launcher opens with the last valid backup or the defaults and skips automatic sign-in. Review **Настройки** and select **Сохранить** to confirm. Before replacing a damaged file, MineRust saves a separate copy of the original bytes. Files it cannot read safely are left in place.

MineRust keeps its data under `%LOCALAPPDATA%\MineRust` and leaves existing launcher installations alone.

| Path | Contents |
| --- | --- |
| `settings.toml` | Selected release, memory, Java path, and optional client ID override |
| `session.json` | Temporary launcher state for crash recovery. During play it records the game version, process ID and creation time. |
| `settings.backup.toml` | Previous valid preferences, initialized on first save |
| `settings.invalid-*.toml` | Damaged preferences preserved on recovery |
| `runtime` | Java runtimes managed by MineRust |
| `cache` | Shared assets, libraries, and logging configuration |
| `cache\releases.json` | Last saved list of release IDs and dates |
| `cache\manifests\<sha1>.json` | Verified game version, asset index and runtime metadata in v0.1.4 |
| `updates\launcher-x64.pending` | Verified launcher download, checked again against GitHub metadata on the next launch |
| `cache\MineRustWatch.exe` | Windows game watcher checked against the embedded copy before each use |
| `versions\<id>\.minerust.watch` | Lock during play and the last process ID, creation time, exit code and diagnostic category |
| `logs\launcher.log` | Local launcher events, with one rotated `launcher.previous.log` |
| `versions\<id>\client.jar` | Official Java Edition client for that release |
| `versions\<id>\.minerust-install.json` | Release ID, Java version, expected client size, and a pending flag during installation |
| `versions\<id>\.minerust.lock` | Per-release file lock, reusable after the process exits |
| `versions\<id>\game` | Saves, settings, and logs for that release |

## Server prototype

The [server](apps/server) listens only on `127.0.0.1:25565` for Java Edition 1.21.1 (protocol 767). It supports status queries, encrypted login, Mojang session verification and a local UUID allowlist. **One verified player can enter a flat test world in Adventure mode.**

The [first playable server milestone](docs/server-mvp.md) targets a 15-minute run through a flat world and two successful reconnects with an unmodified Java 1.21.1 client. The [protocol notes](docs/server-protocol-767.md) and [acceptance route](docs/acceptance.md#server-route) are in Russian.

The server checks an embedded [registry snapshot](apps/server/data/1.21.1/registries.json) before opening the port. Once the client confirms the built-in `minecraft:core` pack for 1.21.1, the server sends 11 registries and 514 tags. Clients without that exact pack receive a disconnect message. The snapshot contains ordered registry keys and relies on the client for the corresponding data.

### Build and test the server

Server and workspace builds compile [OpenSSL from source](https://docs.rs/openssl/latest/openssl/#vendored). On Windows, use the MSVC C++ build tools and native [Strawberry Perl](https://strawberryperl.com/). If multiple versions of Perl are installed, set `OPENSSL_SRC_PERL` to the full path of the native `perl.exe` before building. On Linux, install a C toolchain, Make and Perl. Building only `minerust-launcher` does not require these server dependencies.

To inspect the embedded data without reading the allowlist or opening a port, run

```powershell
cargo run --locked -p minerust-server -- --check-registries
```

The compiled server needs no Minecraft installation or external data files for this check. [Regeneration instructions and sources](docs/server-protocol-767.md#configuration) are for contributors only.

To check the running server, run the following commands from the repository root in separate terminals.

```powershell
cargo run --locked -p minerust-server
```

```powershell
cargo run --locked -p minerust-launcher -- status 127.0.0.1:25565
```

The query prints the server version, protocol, player count and round-trip time. With no configuration, the server still answers status requests. An attempt to join returns “MineRust · Вход пока закрыт” (login is currently closed).

### Enable online login locally

1. Copy [server.example.toml](apps/server/server.example.toml) to `.minerust/server.local.toml` under the repository root. Create the directory if needed. Keep this file local.
2. Add your Minecraft Java **profile UUID** as a quoted string inside `allowed_uuids` and restart the server. An empty list keeps login closed. Invalid configuration stops startup.
3. Start an unmodified Java 1.21.1 client with a valid online session and connect to `127.0.0.1:25565`. The client and server both need access to Mojang's session service. No Microsoft token or launcher client ID goes in the server configuration.

You should spawn at `(0.5, 64, 0.5)` on an orange marker between two paths. Press F3 to check the coordinates and daylight. The server sends a fixed square of 5×5 to 9×9 chunks depending on your view distance. With a radius of four chunks, moving past ±63 on either axis returns you to spawn. Movement validation and loading new terrain as you move are still in development. The world is read-only. Stop the server with Ctrl+C.

An unmodified 1.21.1 client launched through Prism on Windows x64 [entered the world twice](docs/acceptance.md#server-tests) on the same server process. The first connection lasted over two minutes. Status changed to `1/1` after the client acknowledged its position and the first chunk batch, then returned to `0/1` on disconnect. MineRust Launcher sign-in requires a separate check.

## Development checks

GitHub Actions checks the [launcher](.github/workflows/launcher-release.yml) and [server](.github/workflows/ci.yml) separately on Windows and Ubuntu. Shared protocol changes trigger both workflows. The launcher workflow builds the Windows executable in parallel with its checks and tests the installer after both succeed. Only a matching version tag can publish an update. To check the entire workspace locally, run

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --workspace
```

The [authentication tests](apps/launcher/src/auth/tests.rs) and [download tests](apps/launcher/src/download/tests.rs) use synthetic responses on loopback. For additional Windows checks, run `cargo build --locked --release -p minerust-launcher` and `.\packaging\windows\build.ps1`, then run `cargo test --locked -p minerust-launcher -- --ignored`. The [update tests](apps/launcher/src/updates/tests.rs) query public release metadata and replace a running test executable in a temporary directory. Other checks read live manifests, test the interface without opening a window, switch releases in a temporary directory, download and repair a temporary Java runtime, and use a disposable Credential Manager entry. The [launch tests](apps/launcher/src/app/tests/launch.rs) exercise a real Java 21 process with a version query and a missing test class. They use synthetic account data without downloading or launching Minecraft.

To regenerate the interface previews in `target/launcher-preview`, run `cargo test --locked -p minerust-launcher render_previews -- --ignored`. The renderer uses a temporary profile with no account details. The populated library previews use simulated installations.

Project notes in Russian · [MVP roadmap](docs/mvp.md) · [Architecture](docs/architecture.md) · [Account setup](docs/microsoft.md) · [Release checklist](docs/acceptance.md)

---

MineRust is an independent project. It is not affiliated with, endorsed by, or supported by Mojang or Microsoft. Game files are downloaded from official services and are excluded from this repository. The [Minecraft EULA](https://www.minecraft.net/en-us/eula) applies to the game.
