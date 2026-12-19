# Releasing Termux:Float (this fork)

**English** | [简体中文](RELEASING.zh-CN.md)

This documents how this fork cuts a release so the next one only takes a few minutes.
##



### What CI produces

On trusted `main` pushes, scheduled runs and manual runs on `main`, the central CI builds the release APK **twice** — same code, two signatures. Pull-request CI withholds the signing secret and builds only the test-key artifact. The CI project matrix selects this app on changed paths and preserves its every-other-month scheduled artifact; the Release router selects it only for a published release (or an explicit manual retry):

| Artifact | Tag pattern | Signed with | Installable next to |
| --- | --- | --- | --- |
| `termux-float-app_<ver>+github.release.apk` | `vX.Y.Z(+sha).github.release` | the bundled `app/testkey_untrusted.jks` | Termux builds signed with the same test key (upstream GitHub builds, local debug builds) |
| `termux-float-app_<ver>+emacs.release.apk` | `vX.Y.Z(+sha).emacs.release` | the GNU Emacs build key | the re-signed Termux app (required by `android:sharedUserId="com.termux"` for tmux session sharing) |

The emacs variant is **skipped with a workflow warning** when no keystore is
configured — set one of these in the repo settings so it is always produced:

- Secret `EMACS_KEYSTORE_BASE64` — the keystore file base64-encoded
  (`base64 -w0 emacs.keystore`).
- Or repository variable `EMACS_KEYSTORE_URL` — a URL the runner can `curl` the
  keystore from.

The alias/password are not needed: `app/build.gradle` already defaults them to the
public values (`emacs keystore` / `emacs1`).

Note on "F-Droid signed": a package installable next to F-Droid's Termux can only be
produced by F-Droid itself — it requires their private signing key, and
`sharedUserId` makes a wrong signature fail install outright. The `+github` artifact
is the distribution build for anything else.
##



### Cutting a release

1. **Bump the version** in `app/build.gradle`:
   - `versionName` — semantic version (`0.21.0`); the CI also validates it.
   - `versionCode` — bump by one (`1005` → `1006`).
   - Update the "Latest version" line in `README.md` and `README.zh-CN.md`.
2. **Commit** with the repo's conventional-commit style
   (`feat(ui):`, `fix(lint):`, `build(signing):`, …) and push to `main`.
3. **Build and verify**: on this fork, push and release events do not start the
   workflows — GitHub disables them for forked repositories until they are enabled
   on the Actions page. Dispatch the build manually instead:

   ```sh
   gh workflow run monorepo-ci.yml --ref main -f project=termux-float-modern
   gh run watch --exit-status   # the newest run
   ```

   A green run means both signing variants build in CI before a tag exists.
4. **Tag and publish**: create the tag `termux-float-modern-v<versionName>` and the GitHub release,
   then let the central `release.yml` workflow build the tag (or dispatch it manually if fork events are disabled):

   ```sh
   gh release create termux-float-modern-v<ver> --target main --title termux-float-modern-v<ver> --notes-file -  # notes on stdin
   gh workflow run release.yml --ref main -f tag=termux-float-modern-v<ver>
   ```

   The `release.yml` Termux profile builds both APKs and attaches them plus
   `checksums-sha256.txt` to the release; it also runs on `release: published`
   when workflow events are enabled. A failed APK build, asset transfer or asset upload
   deletes the release and tag; setup failures and cancelled runs leave them intact.
   Re-running on a release that already carries same-named assets fails the upload and
   triggers the same cleanup.
5. **Verify**: download the release APKs, check `checksums-sha256.txt`, install the
   emacs-signed APK next to the re-signed Termux and confirm session sharing works.
##



### Local builds

The release build signs with `emacs` automatically when `local.properties` points at
the keystore:

```properties
sdk.dir=/path/to/android/sdk
emacs.keystore.path=/path/to/emacs.keystore
```

then `./gradlew assembleRelease` → `app/build/outputs/apk/release/`. Remove the
`emacs.keystore.path` line (or `local.properties` itself) to get the testkey build.

Gotchas seen on this machine, in case they come back:

- The Gradle wrapper (8.9) may not have the AGP cache; the system Gradle under
  `~/.guix-home/profile/bin/gradle` works with
  `GRADLE_USER_HOME=/home/brokenshine/.local/share/gradle`.
- If `dl.google.com` is unreachable, inject a mirror with an init script
  (e.g. `-I /tmp/aliyun-mirror.init.gradle` pointing at `maven.aliyun.com`).
- AGP 8.7 asks for Build Tools 34; with only 35+ installed set
  `android.buildToolsVersion = '35.0.1'` via the same init script.
