# Releasing the xquad toolchain

Cutting a release publishes these artefacts in one shot from a single
`v<X.Y.Z>` git tag:

| # | Artefact | Registry | Ordering |
|---|----------|----------|----------|
| 1 | [`xqvm`](xqvm/) | crates.io | before xqasm |
| 2 | [`xqasm`](xqasm/) | crates.io | last Rust crate |
| 3 | `xquad`: 4 abi3 wheels (Linux x86_64 and aarch64, macOS arm64 and x86_64) + sdist, carrying `xqffi`, `xqcp`, `xqsa`, `xquad` and the `xquad` command | PyPI | after the crates |
| 4 | Release page | GitHub Releases | last -- `release-notes` |

`.github/workflows/ci.yml` publishes them when it runs on the tag; see
that file for the exact ordering and conditions. `xquad` is the only PyPI distribution: maturin
builds it from the root `pyproject.toml`, compiling the `xqffi` crate
into the wheel. `xqffi` the Rust *crate* stays `publish = false`
(cdylib-only, shipped inside the `xquad` wheel). The release-notes step builds
the GitHub release page from the release pull request's summary and the
notes [git-cliff] generates from conventional-commit history (config in
[`cliff.toml`](cliff.toml)); no in-tree `CHANGELOG.md` exists -- the
release page is the canonical view. "Release page" under "Post-flight"
covers the page and fixing one.

Other files, the release template among them, still use the job names
from the GitLab pipeline. The GitHub names are:

| GitLab job | GitHub check |
| --- | --- |
| `verify:policy`, `verify:python` | `verify / policy`, `verify / python` |
| `test:substrate`, `test:windows` | `test / substrate`, `windows / windows` |
| `docs:publish` | `docs / publish` |
| `release:macos-wheels` | `macos-wheels / wheels` |
| `release:validate` | `release-validate` |
| `release:crates` | `publish-crates` |
| `release:pypi` | `publish-pypi` |
| `release:notes` | `release-notes` |
| `release:auto-tag` | the `Release auto-tag` workflow |
| `release:prepare` | none; done by hand, see "Release PR flow" |

[git-cliff]: https://git-cliff.org/

## Prerequisites (one-time)

**Trusted Publishing (OIDC)** -- no registry token is stored. Each publish
job exchanges a GitHub OIDC token for a short-lived registry token, and
the registry checks where the request came from. A trusted publisher
must exist for each package:

| | crates.io | PyPI |
| --- | --- | --- |
| Packages | `xqvm` and `xqasm`, one publisher each | `xquad` |
| Repository | `QuipNetwork/xquad` | `QuipNetwork/xquad` |
| Workflow | `ci.yml` | `ci.yml` |
| Environment | `crates` | `pypi` |

The workflow is `ci.yml`, where the publish jobs are, and not
`release-auto-tag.yml`. The `crates` and `pypi` environments are in the
repository's **Settings → Environments**. Neither restricts which
branches or tags may use it.

**Repository secrets** (**Settings → Secrets and variables → Actions**):

- `DWAVE_API_TOKEN` -- the D-Wave Leap token `hardware / qpu` runs with.
  The hardware jobs gate a release, so nothing publishes without it.
- `NETLIFY_BUILD_HOOK` -- the docs host's build hook, called by
  `docs / publish`. The docs jobs gate a release too.

Up to 0.5, `xqffi`, `xqcp` and `xqsa` were separate PyPI projects. From
0.6.0 they ship inside the `xquad` wheel. Their Trusted Publishers are
retired by hand once the v0.6.0 tag has published; their 0.4.x and
0.5.x releases stay on PyPI.

## Pre-flight

Before cutting a tag:

1. **Watch `release-validate`.** It runs in every `ci.yml` run whose
   earlier jobs passed -- pull request, push, and the tag itself -- with
   the same setup `publish-pypi` uses. If it is red on `main`, do not
   merge the release PR: merging *is* the tagging action, and the
   `Release auto-tag` workflow creates the tag without waiting for
   anything else, so there is no window between the two in which to
   decide not to tag.

   If a tag does get cut against a red tree, nothing reaches a registry:
   the tag's run goes through `release-validate` again ahead of
   `publish-crates`, and fails there. To re-cut, fix the issue on
   `main`, delete the tag, and tag by hand ("Legacy manual flow"). The
   `protect-release-tags` ruleset lets nobody delete or move a `v*` tag,
   so an admin has to disable it for the deletion and enable it again.
2. **Verify Substrate pallet coordination.** Crate renames force
   major-version bumps downstream. Ping the pallet team before the
   first `xqvm 0.1.0` release so their pins move atomically; for
   non-breaking bumps (`0.1.x → 0.1.y`) a ping is courtesy.
3. **Verify workspace version is bumped.** Run
   `make check-version-sites TAG=vX.Y.Z`; it compares every version
   site in the tree against the tag and names the ones that disagree.
   `make list-version-sites` prints the full list. Between releases
   main carries the next version with a prerelease suffix, so this step
   is normally a matter of dropping that suffix rather than choosing a
   new number.

   The tag's run makes the same comparison inside `release-validate`,
   so a tag cut against an unbumped tree fails before `publish-crates`
   and nothing reaches a registry. Running it here is how you find out
   before the tag exists rather than after.
4. **Preview release notes** with `make changelog-release VERSION=vX.Y.Z`.
   The output `CHANGELOG.md` is gitignored; it lets you sanity-check
   what the release page will say before tagging. The render
   should contain exactly one `## [` section, for this release alone --
   `make changelog-release VERSION=vX.Y.Z STRIP=all OUTPUT=-` prints it
   to stdout so you can count. Zero sections means an rc tag in the
   range is being treated as a release boundary when it should not be;
   more than one means the range leaked an earlier release's commits
   in. `make check-release-notes` is the automated version of this same
   check, run against every past release in `verify / policy`. If a
   conventional-commit subject was poorly worded, fix it on the
   relevant feature branch and re-merge before cutting the tag. The
   page adds the release summary and the package sections around this
   render; `make release-page VERSION=vX.Y.Z SUMMARY=<file>` prints it
   whole, with the summary read from that file the way the tag will
   take it.
5. **Run the release checks locally** before pushing with
   `make check-release` (or `make preflight-release`, the same thing
   under a preflight-shaped name; it is deliberately kept out of plain
   `make preflight`). It is the same `make -k check-release` that
   `release-validate` runs in CI, so it needs the same tooling that
   job's "Install publish tools" step installs:

       uv tool install "maturin==$(sed -n 's/^MATURIN_VERSION[[:space:]]*:=[[:space:]]*//p' Makefile)" --with ziglang==0.17.1
       uv tool install 'twine>=6.1'
       bash scripts/install-cargo-tools.sh --only cargo-zigbuild
       rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
       export PATH="${HOME}/.local/share/uv/tools/maturin/bin:${PATH}"

   The `PATH` export is not optional. Both Linux wheels are
   cross-compiled with zig as the linker, and
   `cargo-zigbuild` locates zig by running `python3 -m ziglang`, so the
   `python3` first on `PATH` has to be maturin's own venv python, which
   is where `--with ziglang` put the package. Without it the run fails
   at `Failed to find zig` on the first wheel. On a host that is not
   Linux the run also builds a wheel for that host, which the smoke test
   installs; it is never uploaded. The maturin version is
   `MATURIN_VERSION` in the Makefile.

   The two macOS wheels are built by `macos-wheels / wheels` on a Mac
   runner, not by `release-validate`. On an Apple Silicon Mac,
   `make check-macos-wheels` runs the same script
   (`scripts/macos-wheels.sh`): it builds both wheels into
   `dist-macos/` with the pinned maturin and installs each into a clean
   venv, then imports `xquad` and `xqffi` and runs a program through
   `xquad vm run`. It needs rustup and uv only. The x86_64 wheel is
   checked under Rosetta; on a Mac without Rosetta the script warns
   that it was not checked, and that wheel has to be checked by hand on
   an Intel Mac before it is published. On a tag the script fails
   instead of warning, so a release never uploads an unchecked wheel.

## Cutting a release

### One-time setup (GitHub repository)

1. **Rulesets.** `protect-release-tags` stops anyone from deleting or
   moving a `v*` tag; it does not restrict who may create one.
   `protect-main-dev-release` blocks deletion and force pushes on `main`,
   `dev` and `release/*`, with a bypass for repository admins. Neither
   requires a pull request, a review or a green check. `main` takes
   direct pushes for the reopening bump only, and
   `scripts/check-main-direct-push.sh` reports any other after the fact.
   Protecting `release/*` is what runs the full CI tier, hardware
   included, on a push to a release branch. The reasoning is in
   [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md).
2. **Merge methods.** Merge commits must stay allowed: a release never
   squashes. Squash and rebase merges are allowed as well, so the choice
   is made on the merge button each time.
3. **Actions.** `Release auto-tag` uses the workflow's own
   `GITHUB_TOKEN`, with the permissions its file asks for. It needs no
   personal access token.

### Release PR flow (standard)

There are two long-lived lines, and the first decision is which one this
release comes from: a **patch** (`vX.Y.Z`, Z > 0) is cut from `main`, the
non-breaking line, and a **minor** (`vX.Y.0`) is cut from `dev`, the
breaking one. The source line freezes until the release merges. Both
kinds merge into `main`. The protocol behind this -- routing, the freeze,
the back-merge -- is in
[`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md) and is
not restated here.

```sh
# 1. Create a release branch from its line: origin/main for a patch,
#    origin/dev for a minor. The branch name must match release/vX.Y.Z
#    exactly -- the Release auto-tag workflow takes the version from it.
git fetch origin && git switch -c release/vX.Y.Z origin/main   # or origin/dev

# 2. Bump. Set every version site, then regenerate the lockfiles.
#    `make set-version` writes all of them, in the Cargo spelling;
#    `make list-version-sites` prints them. That list lives in
#    scripts/check-version-sites.py and is not repeated here, so the
#    prose cannot fall behind the check. In shape it is: every crate
#    manifest, the two workspace dependency aliases in Cargo.toml, and
#    the pallet fixture's lock entry. The root pyproject.toml carries no
#    version: maturin takes it from xqffi/Cargo.toml.
make set-version VERSION=X.Y.Z
#    Then regenerate: `cargo check` (Cargo.lock), then
#    `make regen-uv-lock` (uv.lock), which runs the pinned uv from the
#    Makefile's UV_VERSION. Not a plain `uv lock`: a newer local uv
#    rewrites uv.lock to a newer lock revision, and CI's uv reads that
#    as current, so nothing catches it. A plain version bump leaves
#    uv.lock unchanged, since the root project's version is dynamic and
#    uv records none; the step matters when a dependency or the uv pin
#    moved, and `make check-uv-lock` (`uv lock --check`, in
#    `verify / python` and `preflight-py`) fails when uv.lock is stale
#    against pyproject.toml. Also run `cargo update -p xqvm
#    --manifest-path fixtures/pallet-xqvm/Cargo.toml` (standalone
#    workspace with its own lock, which check-uv-lock does not reach).
#    That one is enforced too, but by a different guard: the fixture
#    takes xqvm by path, and `make test-substrate-fixture` builds it with
#    `cargo test --locked`, so skipping this `cargo update` hard-fails
#    `test / substrate` in CI and `make preflight-rs` locally with a lockfile
#    error rather than drifting until the version-site guard notices.
#    Then confirm: `make check-version-sites TAG=vX.Y.Z`.
git commit -s -am "chore: bump workspace to X.Y.Z"

#    Both lines carry a `-dev` version between releases -- `main` the
#    next patch, `dev` the next minor -- so this step usually just drops
#    the suffix. The suffix no longer carries the resolution argument it
#    was introduced with: `check-crate-publish` packages every workspace
#    member into a scratch tree and resolves each against the locally
#    packaged siblings rather than against crates.io, so a workspace
#    version that names an already-published release can no longer pull
#    a sibling from crates.io in place of the local source. See the
#    `check-crate-publish` comment in the Makefile for what that target
#    does and why. It is now enforced rather than conventional:
#    `check-version-sites` fails on `main` or `dev` when either carries a
#    release version, which is what the reopening step below answers.
#
#    The two ecosystems spell prereleases differently and always have:
#    Cargo wants SemVer (`0.4.0-dev`, `0.3.0-rc1`), Python wants PEP 440
#    (`0.4.0.dev0`, `0.3.0rc1`). One version number, two spellings.

# 3. Push, and open the release PR as a draft.
git push -u origin release/vX.Y.Z
gh pr create --draft --base main --title "release: vX.Y.Z" \
  --body-file .gitlab/merge_request_templates/release.md
```

GitHub does not offer the release template by itself, which is why the
command names it. In the opened PR, replace every `vX.Y.Z` placeholder,
tick the release type (Patch when Z > 0, Minor when Z is 0), and request
review from the other maintainer. `scripts/prepare-release.py` did the
bump and opened the request on GitLab; it calls GitLab's API and is not
ported.

Mark the PR ready when the release is ready to merge. `verify / policy`
checks its title against the commit grammar through
`scripts/check-mr-title.sh`. Editing a title does not start a run, so a
title changed after the last push is not rechecked. `release` is a type
in `scripts/commit-grammar.sh`, and git-cliff drops it.

Because a release merges unsquashed, the title is not a commit subject.
It reaches `main` only in the body of the merge commit, below GitHub's
`Merge pull request #N from QuipNetwork/release/vX.Y.Z` subject. git-cliff
skips that subject, so a late title edit cannot remove anything from the
release notes.

`verify / policy` also checks containment: the release branch must contain
`origin/main`, or it would ship without everything `main` fixed since it
was cut. A minor release branch cut from a `dev` that is missing a
back-merge fails here, and the fix is to back-merge `main` into it.

GitHub does not let an author approve their own pull request, so the
maintainer who opened the release cannot approve it. By convention the
other maintainer approves it before it merges, after the last push. No
rule enforces that.

The template splits its checklist in two. Boxes under "Checked by CI"
name the job that proves them, and are ticked from that job's result.
Boxes under "Checked by a person" are judgements or actions at merge
time, and an agent never ticks them. One box under "Checked by CI" has
no counterpart on the tag: `test:windows` (now `windows / windows`) is
green. The tag run's publish chain does not wait on that job, because it
runs on a single Windows machine and a release uploads nothing built for
Windows, so this pull request's run is where a release is checked on
Windows.
The "Release summary" section is the top of the public release page:
write it between its two marker comments, and see "Release page" under
"Post-flight" for what it becomes. The "Release notes preview" slot
takes the output of `make release-page VERSION=vX.Y.Z SUMMARY=<file>`,
with the summary saved to that file.

**Merge it without squashing.** A squashed release loses every commit
behind it -- a minor loses everything from `dev`, a patch the fixes
that landed on the release branch -- and the release notes come out
empty with nothing reporting it. Choose **Create a merge commit**. The
tag would still be created after a squash; the automation tolerates it,
the policy does not.

The merge triggers `.github/workflows/release-auto-tag.yml` on `main`,
which runs `scripts/tag-release.py`. It creates the annotated tag
`vX.Y.Z` with the release summary as its message, then starts `ci.yml` on
the tag, which runs the rest of the release pipeline. The start is
explicit because GitHub runs no workflow for a tag its own
`GITHUB_TOKEN` creates; a tag a maintainer pushes needs no such step. If
the workflow fails part way, re-run it: it keeps the tag and starts
`ci.yml` only if the tag has no run yet.

After the tag, two follow-ups, and CI marks each one outstanding until
it lands:

1. **Reopen `main`** at the next patch's `-dev` version, by direct
   push, following step 5 of "Cutting a release" in
   [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md).
   Until it lands, `release-validate` fails on `main`, because `main`
   carries a release version. The commit must change the version and
   nothing else, or `verify / policy` fails on `main`.
2. **Back-merge `main` into `dev`**, by direct push, following the
   recipe in [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md)
   under "Back-merging". After a minor this is also where `dev` takes the
   next minor's `-dev` version. Until it lands, `verify / policy` is red
   on `dev`, from `check-branch-containment`.

`Release auto-tag` is a workflow of its own, so it does not wait for the
merge commit's `ci.yml` run. That is deliberate: the publish gate is
`release-validate` in the **tag's** run, which every publishing job needs.
Waiting would only leave the tag hostage to a flaky hardware job on the
merge commit -- a release that never happens and never goes red.

### Legacy manual flow (fallback)

If you need to tag without a release PR -- a release candidate, or a
recovery when auto-tagging failed:

```sh
# Bump every version site to X.Y.Z first -- step 2 of the release PR
# flow above. This path has no PR and no review, so nothing else will
# catch an unbumped tree before the tag exists.
make check-version-sites TAG=vX.Y.Z

# The tag message is the top of the release page, as Release auto-tag
# writes it from the release PR (see "Release page" under "Post-flight").
# --cleanup=verbatim keeps its `###` headings: git's default cleanup
# strips any line starting with `#` as a comment.
git tag -s --cleanup=verbatim -F summary.md vX.Y.Z
git push origin vX.Y.Z
```

A tag a maintainer pushes starts `ci.yml` by itself, with the same
version-site comparison inside `release-validate`. A tag cut against an
unbumped tree therefore fails ahead of `publish-crates` with nothing
published: delete the tag, bump, and re-cut, as under "If a tag does get
cut against a red tree" above.

Release candidates take this path, and the bump is not optional for
them either: the published version comes from the tree, so the tagged
commit has to carry `X.Y.Z-rcN` (Cargo) / `X.Y.ZrcN` (Python). Cut one
the way a beta is cut -- a throwaway branch off `release/vX.Y.Z`,
`make set-version VERSION=X.Y.Z-rcN` with the lockfiles regenerated, the
tag, and the branch discarded unmerged. The release branch itself stays
at `X.Y.Z` throughout, so nothing has to be bumped back. The procedure
is in [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md)
under "Pre-release snapshots".

A prerelease tag (`-rcN` or `-betaN`) runs the full pipeline through
`publish-crates` and `publish-pypi`, which run on any `v*` tag, but
`release-notes` and `docs / publish` skip a tag with a hyphen in it. A
prerelease publishes crates and wheels with no release page and no
documentation. `cliff.toml`'s `tag_pattern` does not treat a prerelease as a release boundary either:
its commits fold into the following release's notes instead of getting
a page of their own that the real release would then have to absorb a
second time.

---

The tag's `ci.yml` run is fully automatic, with no manual approval. It
repeats the verify and test jobs, then the hardware jobs, then the docs
jobs, and each group must pass before the next one starts:

1. **`docs / publish`** -- calls the docs host's build hook, on a stable
   tag only. It runs before anything is uploaded to a registry, and a
   failure here stops the release.
2. **`release-validate`** -- the same job that ran on the release PR,
   with the same setup `publish-pypi` uses. It also waits for
   `macos-wheels / wheels`. `make -k check-release` checks every version
   site against the tag, dry-runs both crates, and builds,
   `twine check`s and smoke-installs the `xquad` distribution. The
   comparison with the tag is the one part that does nothing on the PR,
   where there is no tag. Nothing is uploaded; this is the gate that
   catches manifest, license and metadata regressions before any
   registry sees them.
3. **`publish-crates`** -- `cargo publish` (OIDC) for `xqvm` → `xqasm`,
   in topological order. A crate already on crates.io at this version is
   skipped.
4. **`publish-pypi`** -- `maturin build` + `twine upload` (OIDC) for
   `xquad`, once `publish-crates` has passed. It uploads the macOS wheels
   that `macos-wheels / wheels` built in the same run.
5. **`release-notes`** -- publishes the GitHub release, titled `vX.Y.Z`
   (`make release-page`): the summary from the tag message, the packages
   and install line, and the changelog git-cliff renders from the
   conventional-commit history between this tag and the release before
   it. Fails, publishing nothing, if a ticket id reaches the page.
   Skipped on a prerelease tag. It runs last, so the page goes live only
   once every package is on its registry.

Watch the run. If a publishing job fails, use **Re-run failed jobs**:
`publish-crates` skips a crate that is already up, `twine upload
--skip-existing` does the same on PyPI, and `release-notes` updates a
release that already exists. Do not retag unless the failure was a
version mistake. If `release-validate` fails, no registry has been
touched: re-run it if the cause was outside the tree, and otherwise
re-cut the tag as under "If a tag does get cut against a red tree" above.

## Post-flight

1. **Verify on the registries.** All three crates (xqvm, xqasm,
   and -- eventually, once we publish it -- xqffi's cdylib) should show
   `vX.Y.Z` within a minute of pipeline completion; the `xquad`
   distribution on PyPI within seconds.
2. **Smoke-test the install.** In a fresh venv on your workstation:

   ```sh
   python3.13 -m venv /tmp/xquad-smoke
   source /tmp/xquad-smoke/bin/activate
   pip install "xquad==X.Y.Z"
   python -c "import xquad; from xquad import vm, asm; v = vm.VM(); print('ok')"
   ```

   On a Mac, run it in a shell with no Rust on `PATH`: pip should
   install the macOS wheel, and a fallback to the sdist fails there
   instead of quietly compiling.

3. **Yank superseded broken releases.** If this release exists to
   replace an unusable one -- v0.3.1's Python wheels carried no
   importable package directory (QUI-1020) -- yank the old version once
   the smoke test above passes: the *Releases* tab under
   `pypi.org/manage/project/<name>/`, and `cargo yank --version X.Y.Z
   <crate>` for crates.io. A yank keeps a resolver from selecting the
   broken version for a fresh install. It does **not** move anyone who
   already installed it, and it does not affect an existing environment
   that already satisfies a requirement -- `pip install -U xquad` is
   what moves those forward.
4. **Notify the pallet team** if this was a major bump they're
   blocked on.

### Release page

`release-notes` publishes the GitHub release `vX.Y.Z`. Its top is the
release summary: the text between the `release-notes:start` and
`release-notes:end` markers of the release pull request, which
`scripts/tag-release.py` copied into the annotated tag at merge, so
editing the pull request afterwards changes nothing. Below it come the
packages, the install line, the documentation link, the changelog
folded into `<details>`, and the diff link to the previous release.
A pull request merged without a summary still tags and publishes, with
this in the summary's place; so does one whose summary names a ticket
id, because the tag is public and the packages publish before the page
is checked:

> **Release summary missing.** This page was published without its
> summary. Maintainers: add it by hand (RELEASING.md, "Release page").

Check the page with `gh release view vX.Y.Z -R QuipNetwork/xquad`.

To fix a page -- the placeholder, an entry that should not be listed,
or a `release-notes` that failed on a ticket id or on a lightweight
tag, which carries no summary -- build it again with the summary in a
file, edit what remains, and replace the release's notes:

```sh
make release-page VERSION=vX.Y.Z SUMMARY=summary.md > page.md
# edit page.md; if an entry is dropped, lower the count in <summary>
gh release edit vX.Y.Z -R QuipNetwork/xquad --notes-file page.md
```

When `release-notes` failed, there may be no release to edit yet. Create
it:

```sh
gh release create vX.Y.Z -R QuipNetwork/xquad --verify-tag \
  --title vX.Y.Z --notes-file page.md
```

An entry that should never be listed is better kept off at the source:
a `Changelog: skip` trailer on its commit (CONTRIBUTING.md, "Release
notes").

## Trouble-shooting

- **`cargo publish` fails with "version already exists":** someone
  already published that version. Either bump to the next one or
  retag to the existing commit on the registry side (rare).
- **`twine upload` fails with 400 File already exists:** partial
  previous upload. The `--skip-existing` flag should make re-runs a
  no-op; if not, check PyPI and either bump the version or delete the
  uploaded file (within 24h) and retry.
- **`publish-pypi` runs but `pip install xquad` still fails:** PyPI
  index propagation can take a few minutes for the *first* release of
  a new package name. Retry after 5 min before digging further.
- **`release-validate` is green but a publish job fails to get its
  token:** `release-validate` uploads nothing and needs no credentials,
  so a green run there does not prove the publish jobs can authenticate.
  Compare the trusted publisher on the registry with the table under
  "Prerequisites": the repository, the workflow file and the environment
  must all match. Each crate has a publisher of its own. Correct it on
  the registry and re-run the failed job.
- **`Release auto-tag` passed but there is no tag:** its log says why. It
  tags only the merge into `main` of a branch in this repository, not a
  fork, named exactly `release/vX.Y.Z`.
- **The tag exists but has no `ci.yml` run:** re-run the `Release
  auto-tag` workflow, which starts the missing run. For a tag it did not
  create, use `gh workflow run ci.yml --ref vX.Y.Z -R QuipNetwork/xquad`.
- **`hardware / cuda` or `macos-wheels / wheels` stays queued:** no
  self-hosted runner with the job's labels is online, and nothing after
  it starts. Nothing has been published. Bring a runner back, or re-run
  the job if it has already failed.
- **`macos-wheels / wheels` fails on the tag with `Rosetta is not
  installed`:** the runner that took the job cannot run the x86_64
  wheel, and a tag does not publish a wheel it has not checked. Re-run
  the job so another Mac takes it, or install Rosetta on that runner
  (`softwareupdate --install-rosetta`).
- **`publish-pypi` fails before uploading with `expected one xquad wheel
  tagged ...`:** `dist/` was not exactly the sdist and the four release
  wheels, so nothing was uploaded. A missing macOS tag usually means the
  artifact from `macos-wheels / wheels` did not arrive: re-run that job,
  then `publish-pypi`.

## What this pipeline does *not* do yet

- **Windows prebuilt wheels.** `pip install xquad` ships prebuilt
  abi3 wheels (CPython >= 3.13) for Linux x86_64 and aarch64 and for
  macOS arm64 and x86_64. Windows users can still install from PyPI --
  pip falls back to the published sdist and builds `xqffi` from
  source, which requires a Rust toolchain (rustc >= 1.85).
- **Automated release preparation.** `make set-version` writes every
  site, but choosing the version, regenerating the three lockfiles and
  opening the release PR are by hand.
- **Signed tags + signed artefacts.** Tags are expected to be git-
  signed (`git tag -s`); crates.io / PyPI artefact signing (sigstore
  cosign, PEP 740) is not wired. Tracked separately.
