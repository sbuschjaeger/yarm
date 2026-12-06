# Linux release and test guide

[Quality checks](../.github/workflows/ci.yml) run on pull requests, main and a daily schedule. [Linux release](../.github/workflows/release.yml) packages Debian 13 amd64 and Fedora 44 x86_64 independently. Each build uses Rust 1.100.0 and a digest-pinned target image. The lockfile’s highest declared dependency minimum is currently Rust 1.96. Build prerequisites are listed in [the preflight script](../install.sh).

## Maintainer procedure

1. Update the version in Cargo.toml, Cargo.lock, debian/changelog and the RPM changelog. Keep the desktop ID stable.
2. Run **Actions → Linux release → Run workflow** on the candidate commit. Download the package artifacts. Inspect the native dependencies, desktop launch and tray results for both distributions. The manual run has read-only repository permissions.
3. After review, create the matching `vX.Y.Z` tag on that commit. The publishing job requires both package tests and the full test suite. It attaches the packages, installer, source archive, SHA-256 manifest and provenance. A failed download verification leaves a draft for inspection and retry.
4. To verify a downloaded asset, download the manifest and matching file, run `sha256sum --check --ignore-missing SHA256SUMS`, then `gh attestation verify FILE -R sbuschjaeger/yarm`.

The [Debian rules](../debian/rules) and [RPM spec](../packaging/yarm.spec) share the Makefile’s staged installation. [Package acceptance](../packaging/ci/package-test.sh) runs in a fresh image, looks up the previous release for that distribution and exercises launcher activation, group persistence, tray and removal. With no previous package it stages a source-prefix installation and checks for a user launcher that shadows the system package. Encrypted session recovery has its own disposable-server test.

## Pull requests and scheduled checks

Run the existing `make test` on every pull request. It checks formatting, compiles all targets, runs Clippy with warnings as errors, and runs the ordinary unit tests. Use the same pinned Rust toolchain for compilation and Clippy. The disposable-server tests are marked ignored and require a separate job. [Clippy CI guidance](https://doc.rust-lang.org/clippy/continuous_integration/index.html)

Add ShellCheck for shell entry points, actionlint for workflow files, desktop-file-validate for the staged launcher and appstreamcli validation for the metainfo. Run cargo-deny against the lockfile for advisories and license policy. Review the initial license inventory before defining an allowlist. Run the advisory check on a schedule so a new advisory can flag an unchanged release. Keep all pull-request jobs read-only and use disposable credentials.

## Acceptance cases

| When | Setup and action | Pass condition |
| --- | --- | --- |
| Pull request | Start disposable Synapse, private Secret Service and headless Mutter. Sign in two identities, open their shared room, send a message and switch identities. | The peer receives the message. Each identity retains its own draft and room selection. |
| Pull request | In an encrypted direct chat, reply, follow the parent link, open a thread and send a thread reply. | The original event is selected, the pane shows the correct root and the peer receives the reply under that root. |
| UI changes | Cycle System, Light, Dark and Lamarr. Restart with Lamarr selected, open Preferences and About, then test high contrast and a narrow window. | The selection survives restart. Text, links and focus remain readable, the room remains accessible, and About shows the build version, author, license and repository. |
| Nightly and release | Run the existing recovery, SSO and OAuth fixtures. Disconnect one server during a send, reconnect, download an encrypted attachment and restart the remembered session. | The healthy account stays usable, the queued send arrives once, downloaded bytes match and the remembered device decrypts history. |
| Each package | Install the artifact with apt or dnf into a clean target image. Launch via the installed desktop entry in a private graphical session. Exercise the tray with and without a StatusNotifier host. | Dependencies resolve, the icon and About version are correct, and Close exits. With a tray host, minimize and reopen preserve the session. |
| Each upgrade | Install the previous published package, create a disposable remembered account and group, then upgrade in place. Remove the package afterward. | The account, encryption store, room layout and app ID survive upgrade. Removal clears package-owned files and preserves user data. For the first release, exercise migration from the current source install and check for a shadowing user launcher. |
| Installer changes | Run preflight on an empty image, then install twice on a provisioned image with a temporary prefix. | Missing requirements are named before compilation. Repeat installation succeeds, the launcher resolves to the selected prefix and a failed build leaves the installed version intact. |

Save failure logs and screenshots from the disposable display. Keep the 1,000-room benchmark on a stable runner and compare trends there. Shared-runner timings are unsuitable as release thresholds.

## GitHub Actions release sequence

1. **Qualify a target.** Choose a named Debian release that supplies the development and runtime dependencies from its normal repositories. Check GTK 4.12+, libadwaita 1.4+, GtkSourceView 5 and libspelling with pkg-config. Record the distro version, minimum tested toolchain and container digest. Repeat this step independently for Fedora.
2. **Trigger on a reviewed version tag.** For a tag such as `v0.2.0`, require the version in Cargo.toml to match. Check out the tag commit and run the pull-request and release acceptance jobs. Pin third-party Actions by commit. Use a manual workflow run to rehearse packaging without publishing.
3. **Build once per distribution.** Build from Cargo.lock in the target distribution, then stage the existing Makefile install with `PREFIX=/usr` and `DESTDIR` set to the package root. Use debhelper and dpkg-buildpackage for Debian, then rpmbuild and a spec file for Fedora. Preserve the desktop ID, D-Bus service and storage paths. Generate native shared-library dependencies and explicitly classify helper programs such as secret-tool and the optional tray typelibs.
4. **Inspect and install the exact artifacts.** Check the file manifests, architecture, version, runtime dependencies and MIT license. Run Lintian or rpmlint, then install and upgrade those package files in fresh test environments. A build container containing development headers cannot establish that runtime dependencies are complete.
5. **Publish after all required jobs pass.** Transfer the tested files to a separate release job. Attach the packages, SHA-256 manifest, source installer and release notes listing supported distributions. Give only the publishing job release-write access. Generate build provenance over the final package bytes where supported. Verify checksums against the downloaded draft assets before publishing. [GitHub artifact attestations](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)
6. **Recover from failure.** Leave a failed candidate unpublished. If a published package is faulty, mark the release accordingly and issue a new version that passes the upgrade test from the faulty one. Preserve published artifact identities.

## Source installer contract

Running `./install.sh --check` should report missing or outdated Rust/Cargo, Make, C/C++ tools, pkg-config, GLib resource compiler and native development libraries, with distro-specific package hints for tested targets. Report Secret Service, spelling dictionaries and tray support separately according to the features they enable.

The default install target is the current user's local prefix. Support an explicit `--prefix` and show it before installation. Reuse the locked release build and Makefile installation paths. Build as the invoking user, stop on a failed check or build, and print the installed executable and launcher paths. Test paths containing spaces, an unwritable prefix and an existing older installation. Dependency installation through the system package manager remains an explicit user action.
