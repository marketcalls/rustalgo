# Building and releasing RustAlgo

RustAlgo is built for Windows, macOS and Linux by GitHub Actions. Two workflows live in `.github/workflows/`:

| Workflow | Runs on | What it does |
| --- | --- | --- |
| `ci.yml` (CI) | every push to `main`, every pull request, or by hand | Frontend lint, unit tests and build; Rust build and tests on Windows, macOS and Linux |
| `release.yml` (Release) | a pushed `v*` tag, or by hand | Builds the installers on six runners and attaches them to a draft release or to the workflow run |

## Installers produced

| Runner | Installers |
| --- | --- |
| `windows-latest` | NSIS setup (`RustAlgo_<version>_x64-setup.exe`, per-user install) and MSI (`RustAlgo_<version>_x64_en-US.msi`) |
| `macos-latest` (Apple silicon) | `RustAlgo_<version>_aarch64.dmg` for Apple silicon Macs (M1 and later) |
| `macos-latest` (cross-compiled for Intel) | `RustAlgo_<version>_x64.dmg` for Intel Macs |
| `macos-latest` (universal) | `RustAlgo_<version>_universal.dmg`, one larger app that runs on both |
| `ubuntu-22.04` | Linux x64: `.AppImage`, `.deb` and `.rpm` |
| `ubuntu-22.04-arm` | Linux ARM64: `.AppImage`, `.deb` and `.rpm` |

The Linux packages are built on Ubuntu 22.04 so that they also run on newer distributions. They need WebKitGTK 4.1 (Ubuntu 22.04 or later, Debian 12 or later, Fedora 38 or later). To save the API secret, they also need a Secret Service keyring such as GNOME Keyring or KWallet.

## Making a release

1. Set the same version in all three files: `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`. Build once locally so that `src-tauri/Cargo.lock` picks up the new version, then commit.
2. Tag the commit and push the tag:

   ```
   git tag v0.1.0
   git push origin v0.1.0
   ```

3. The Release workflow first checks that the tag matches the version in all three files. It then creates a draft release named `RustAlgo v0.1.0` and attaches the installers as each build finishes. A full run takes about 20 to 30 minutes.
4. Open the Releases page and download and test the installers. Edit the notes if needed, then click Publish. Versions below 1.0.0, and versions with a suffix such as 1.1.0-beta.1, are marked as pre-releases.

Running the workflow again for the same version reuses the draft and replaces its files. It refuses to touch a release that is already published, so raise the version instead.

## Test builds without a release

Go to Actions, then Release, then Run workflow. Leave `create_release` unticked to get the installers as workflow artifacts at the bottom of the run page, kept for 90 days. Tick it to also attach them to a draft release for the current version.

## Code signing

The workflows work without any signing secrets, but users will see warnings:

- **Windows:** the installers are unsigned, so SmartScreen shows "Windows protected your PC". Users choose More info, then Run anyway. Signing needs a code signing certificate, or Azure Trusted Signing, configured through `bundle.windows.signCommand` or `certificateThumbprint` in `tauri.conf.json`. This is not wired up yet.
- **macOS:** the app is ad-hoc signed (`bundle.macOS.signingIdentity` is `-`). Gatekeeper blocks it on first launch. Users then open System Settings, Privacy and Security, and choose Open Anyway. For a normal launch, join the Apple Developer Program and add these repository secrets; the Release workflow then signs and notarizes the app automatically:

  | Secret | Value |
  | --- | --- |
  | `APPLE_CERTIFICATE` | base64 of the exported Developer ID Application certificate (`.p12`) |
  | `APPLE_CERTIFICATE_PASSWORD` | the password of that `.p12` file |
  | `APPLE_SIGNING_IDENTITY` | for example `Developer ID Application: Your Name (TEAMID)` |
  | `APPLE_ID` | the Apple ID email used for notarization |
  | `APPLE_PASSWORD` | an app-specific password for that Apple ID |
  | `APPLE_TEAM_ID` | the 10 character team id |

- **Linux:** no signing is needed.

## Not set up yet

- Automatic updates (the Tauri updater plugin with a signing key and a `latest.json` on the release)
- Windows ARM64 installers
