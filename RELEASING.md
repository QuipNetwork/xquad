# Releasing the xquad toolchain

Cutting a release publishes these artefacts in one shot from a single
`v<X.Y.Z>` git tag:

| # | Artefact | Registry | Ordering |
|---|----------|----------|----------|
| 1 | [`xqvm`](xqvm/) | crates.io | before xqasm |
| 2 | [`xqasm`](xqasm/) | crates.io | last Rust crate |
| 3 | `xquad`: 4 abi3 wheels (Linux x86_64 and aarch64, macOS arm64 and x86_64) + sdist, carrying `xqffi`, `xqcp`, `xqsa`, `xquad` and the `xquad` command | PyPI | after the crates |
| 4 | GitLab Release notes | GitLab | last -- `release:notes` |

Triggered by `.gitlab/ci/release.yml`; see that file for the exact
ordering and rules. `xquad` is the only PyPI distribution: maturin
builds it from the root `pyproject.toml`, compiling the `xqffi` crate
into the wheel. `xqffi` the Rust *crate* stays `publish = false`
(cdylib-only, shipped inside the `xquad` wheel). The release-notes step builds
the GitLab Release page from the release merge request's summary and the
notes [git-cliff] generates from conventional-commit history (config in
[`cliff.toml`](cliff.toml)); no in-tree `CHANGELOG.md` exists -- the
release page is the canonical view. "Release page" under "Post-flight"
covers the page, its copy on GitHub, and fixing one.

[git-cliff]: https://git-cliff.org/

## Prerequisites (one-time)

**Protected CI variable** (set once in **Settings → CI/CD →
Variables**; masked + protected):

- `CARGO_REGISTRY_TOKEN` -- crates.io API token from
  `ops@postquant.xyz`. Scope to `xqvm`, `xqasm` publish-new
  + publish-update.

**PyPI Trusted Publishing (OIDC)** -- no long-lived token in CI. The
`xquad` PyPI project must have a GitLab Trusted Publisher configured at
`pypi.org/manage/project/xquad/settings/publishing/` pointing at:

    namespace = quip.network
    project   = xquad
    pipeline  = .gitlab-ci.yml
    env       = release

The matching `release` environment must exist in **Settings → CI/CD →
Environments**, restricted to protected tags `v*`.

Up to 0.5, `xqffi`, `xqcp` and `xqsa` were separate PyPI projects. From
0.6.0 they ship inside the `xquad` wheel. Their Trusted Publishers are
retired by hand once the v0.6.0 tag has published; their 0.4.x and
0.5.x releases stay on PyPI.

## Pre-flight

Before cutting a tag:

1. **Watch `release:validate`.** It runs on every pipeline -- MR,
   push, and the tag pipeline itself -- using the same setup
   `release:pypi` uses. If it is red on `main`, do not merge the
   release MR: merging *is* the tagging action, and `release:auto-tag`
   pushes the tag within seconds of the merge, so there is no window
   between the two in which to decide not to tag.

   If a tag does get cut against a red tree, nothing is lost and
   nothing leaks. The tag pipeline runs `release:validate` again ahead
   of `release:crates`, so it fails at the same step with no registry
   touched. Delete the tag, fix the underlying issue, and re-cut.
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

   The tag pipeline runs the same comparison inside `release:validate`,
   so a tag cut against an unbumped tree fails before `release:crates`
   and nothing reaches a registry. Running it here is how you find out
   before the tag exists rather than after.
4. **Preview release notes** with `make changelog-release VERSION=vX.Y.Z`.
   The output `CHANGELOG.md` is gitignored; it lets you sanity-check
   what the GitLab Release page will say before tagging. The render
   should contain exactly one `## [` section, for this release alone --
   `make changelog-release VERSION=vX.Y.Z STRIP=all OUTPUT=-` prints it
   to stdout so you can count. Zero sections means an rc tag in the
   range is being treated as a release boundary when it should not be;
   more than one means the range leaked an earlier release's commits
   in. `make check-release-notes` is the automated version of this same
   check, run against every past release in `verify:policy`. If a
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
   `release:validate` runs in CI, so it needs the same tooling that
   `.gitlab/ci/setup.yml` installs for that job:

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

   The two macOS wheels are built by `release:macos-wheels` on a Mac
   runner, not by `release:validate`. On an Apple Silicon Mac,
   `make check-macos-wheels` runs the same script
   (`scripts/macos-wheels.sh`): it builds both wheels into
   `dist-macos/` with the pinned maturin and installs each into a clean
   venv, then imports `xquad` and `xqffi` and runs a program through
   `xquad vm run`. It needs rustup and uv only. The x86_64 wheel is
   checked under Rosetta; on a Mac without Rosetta the script warns
   that it was not checked, and that wheel has to be checked by hand on
   an Intel Mac before it is published. On a tag pipeline the script
   fails instead of warning, so a release never uploads an unchecked
   wheel.

## Cutting a release

### One-time setup (per GitLab project)

1. **Settings → Repository → Protected tags** -- add pattern `v*`,
   allowed to create: Maintainers. This restricts who can push tags
   manually and ensures the CI-created tag is protected.
2. **Settings → CI/CD → Variables** -- add `GITLAB_API_TOKEN` (project
   access token, `api` scope, protected, masked and hidden). Protected is
   the setting that matters: `release:prepare` runs the release branch's
   own scripts with this token, and a protected variable is only given
   to pipelines on protected refs, never to one on an unprotected
   branch. `write_repository` is the minimum
   needed to push tags; full `api` is simpler to configure. Used by
   `release:auto-tag` to look up the merged MR and push the tag, and by
   `release:prepare` to push the version bump and open the release MR,
   which needs both `api` and `write_repository`. Its bot user must be
   a Maintainer, so it can push to `release/*`. The token expires on
   2027-06-02, and from then on both jobs fail until it is replaced.
3. **Settings → Repository → Protected branches** -- protect `main`
   (push: the code owners in `.gitlab/CODEOWNERS`, named one by one;
   merge: Maintainers), `dev` and `release/*` (push and merge:
   Maintainers), force push off on all three. `main` takes direct pushes
   for the reopening bump only, which `scripts/check-main-direct-push.sh`
   enforces in CI. Protecting
   `release/*` is what runs the full CI tier, hardware included, on a
   release candidate. The table and the reasoning are in
   [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md).
4. **Settings → Merge requests** -- squash commits when merging:
   "Allow, off by default". A release merge must not squash, and under
   "Require" it cannot be stopped. Merge request title pattern: the
   Conventional Commits grammar, so a bad title is rejected on the form
   before a pipeline has to catch it.

The project's approval rule is one approval from any member, and an
author cannot approve their own merge request. `.gitlab/CODEOWNERS` is
advisory -- code owner approval is off on every protected branch.

### Release MR flow (standard)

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
#    exactly -- release:prepare reads the version from it, and the CI
#    auto-tag job matches the merge SHA against the MR API to find it.
git fetch origin && git switch -c release/vX.Y.Z origin/main   # or origin/dev

# 2. Optional: bump by hand. release:prepare makes this commit on the
#    first push when it is missing, so a cut is steps 1 and 3. Made
#    here instead, it is the same change, and CI finds nothing to bump.
#    Set every version site, then regenerate the lockfiles.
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
#    `verify:python` and `preflight-py`) fails when uv.lock is stale
#    against pyproject.toml. Also run `cargo update -p xqvm
#    --manifest-path fixtures/pallet-xqvm/Cargo.toml` (standalone
#    workspace with its own lock, which check-uv-lock does not reach).
#    That one is enforced too, but by a different guard: the fixture
#    takes xqvm by path, and `make test-substrate-fixture` builds it with
#    `cargo test --locked`, so skipping this `cargo update` hard-fails
#    test:substrate in CI and `make preflight-rs` locally with a lockfile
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

# 3. Push. CI bumps the branch if step 2 was skipped, and opens the MR.
git push -u origin release/vX.Y.Z
```

The push starts `release:prepare` (`.gitlab/ci/release.yml`; the steps
are in `scripts/prepare-release.py`). If the branch is not at X.Y.Z with
current lockfiles, it runs `make set-version VERSION=X.Y.Z`, regenerates
`Cargo.lock` and `uv.lock`, and pushes `chore: bump workspace to X.Y.Z`,
signed off by the `GITLAB_API_TOKEN` bot. It never force-pushes: if the
branch moved meanwhile, it checks the new tip, and passes only if that
tip already carries a bump. Then, if no merge request is open from the
branch, it opens a draft into `main` from the `release` template, with
the version filled in, the release type ticked from the version (Patch
when Z > 0, Minor when Z is 0), and both maintainers as reviewers.

The bump commit's own pipeline runs `release:prepare` again, finds
nothing to bump, and finds the MR open. Re-running the job, or bumping by
hand before CI does, also ends with one bump commit and one MR. The job
runs only on branch pipelines, which exist only while no MR is open from
the branch, so an MR opened by hand first is left as it is; add both
reviewers to it yourself. Once the job has started, the unbumped
commit's pipeline is not cancelled by the bump's, and runs to the end.

`release:prepare` titles the MR `Draft: release: vX.Y.Z`; take the
`Draft:` prefix off when the release is ready to merge. The title is
checked against the commit grammar twice: by the title pattern
on the merge request form, and by `verify:policy` through
`scripts/check-mr-title.sh`. `release` is a type in
`scripts/commit-grammar.sh`, and git-cliff drops it.

Because a release merges unsquashed, the title is not a commit subject.
It reaches `main` only inside the merge commit's message, below a
GitLab-generated `merge: branch 'release/vX.Y.Z' into 'main'` subject
that git-cliff skips, so a title edited after the last pipeline cannot
remove anything from the release notes.

`verify:policy` also gates the merge on containment: the release branch
must contain `origin/main`, or it would ship without everything `main`
fixed since it was cut. A minor release branch cut from a `dev` that is
missing a back-merge fails here, and the fix is to back-merge `main`
into it.

The MR targets `main`, and its author is the `GITLAB_API_TOKEN` bot, so
both @kleczkowski and @meganathanmanish can approve it. GitLab blocks an
author's own approval, which is why a release a maintainer opened could
only ever be approved by the other one. The project rule asks for one
approval; a release gets both by convention -- the last box under
"Checked by a person" in the template, checked before merging. No rule
enforces it, because a two-approval rule on `main` would also apply to
every patch merge request before 1.0. Approvals reset on push, so they
are given after the bump has landed.

The template splits its checklist in two. Boxes under "Checked by CI"
name the job that proves them, and are ticked from that job's result.
Boxes under "Checked by a person" are judgements or actions at merge
time, and an agent never ticks them. One box under "Checked by CI" has
no counterpart on the tag: `test:windows` is green. The tag pipeline's
publish chain does not wait on that job, because it runs on a single
Windows machine and a release uploads nothing built for Windows, so
this merge request's pipeline is where a release is checked on Windows.
The "Release summary" section is the top of the public release page:
write it between its two marker comments, and see "Release page" under
"Post-flight" for what it becomes. The "Release notes preview" slot
takes the output of `make release-page VERSION=vX.Y.Z SUMMARY=<file>`,
with the summary saved to that file.

**Merge it without squashing.** A squashed release loses every commit
behind it -- a minor loses everything from `dev`, a patch the fixes
that landed on the release branch -- and the release notes come out
empty with nothing reporting it. `release:auto-tag` would still find
the merge, since it matches `CI_COMMIT_SHA` against both
`squash_commit_sha` and `merge_commit_sha`; the automation tolerates
either, the policy does not.

The merge triggers `release:auto-tag` on `main`, which pushes tag
`vX.Y.Z`. The tag then fires the rest of the release pipeline.

After the tag, two follow-ups, and CI marks each one outstanding until
it lands:

1. **Reopen `main`** at the next patch's `-dev` version, by direct
   push, following step 5 of "Cutting a release" in
   [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md).
   Until it lands, `release:validate` fails on `main`'s pipelines,
   because `main` carries a release version. The commit must change
   the version and nothing else, or `verify:policy` fails on `main`.
2. **Back-merge `main` into `dev`**, by direct push, following the
   recipe in [`docs/guide/gitflow-protocol.md`](docs/guide/gitflow-protocol.md)
   under "Back-merging". After a minor this is also where `dev` takes the
   next minor's `-dev` version. Until it lands, `dev`'s pipelines carry a
   standing red from `check-branch-containment`.

`release:auto-tag` carries `needs: []`, so it does not wait for the
merge commit's own `verify` / `test` / `hardware` / `docs` jobs -- the
tag lands within seconds of the merge, not an hour later. That is
deliberate: the publish gate is `release:validate` on the **tag**
pipeline, which every publishing job hangs off by `needs:`. Waiting
here would only add a third run of a check that has already passed on
this MR, while leaving the tag itself hostage to a flaky hardware job
on the merge commit -- a release that never happens and never goes
red. See the job's comment in `.gitlab/ci/release.yml`.

### Legacy manual flow (fallback)

If you need to tag without a release MR -- a release candidate, or a
recovery when auto-tagging failed:

```sh
# Bump every version site to X.Y.Z first -- step 2 of the release MR
# flow above. This path has no MR and no review, so nothing else will
# catch an unbumped tree before the tag exists.
make check-version-sites TAG=vX.Y.Z

# The tag message is the top of the release page, as release:auto-tag
# writes it from the release MR (see "Release page" under "Post-flight").
# --cleanup=verbatim keeps its `###` headings: git's default cleanup
# strips any line starting with `#` as a comment.
git tag -s --cleanup=verbatim -F summary.md vX.Y.Z
git push origin vX.Y.Z
```

The tag push triggers the release pipeline identically, including the
same version-site comparison inside `release:validate`. A tag cut
against an unbumped tree therefore fails ahead of `release:crates` with
nothing published: delete the tag, bump, and re-cut, as under "If a tag
does get cut against a red tree" above.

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
`release:crates` and `release:pypi` -- both share the `.on-release-tag`
rule, so its artefacts publish the same as any other tag -- but
`release:notes` and `docs:publish` match `cliff.toml`'s `tag_pattern`
instead, three numeric fields and nothing else. A prerelease publishes
crates and wheels with no GitLab Release page and no documentation.
`tag_pattern` does not treat a prerelease as a release boundary either:
its commits fold into the following release's notes instead of getting
a page of their own that the real release would then have to absorb a
second time.

---

The tag push triggers a fully-automatic pipeline in stage `release`:

1. **`release:validate`** -- the same job that ran on the release MR's
   own pipeline, using the same setup `release:pypi` uses. `make -k
   check-release` checks every version site against `$CI_COMMIT_TAG`,
   dry-runs both crates, and builds, `twine check`s and
   smoke-installs the `xquad` distribution against the tagged
   commit. The version check is the one part that does nothing on the
   MR pipeline, where there is no tag to compare against, so the tag
   pipeline is the first run that exercises it.
   Nothing is uploaded; this is the gate that catches manifest
   / license / metadata regressions before any registry sees them --
   and because it already ran green on the MR, a broken release setup
   fails there instead of mid-release. Its last step is a HEAD request
   against `RELEASE_CLI_URL`, the same pinned URL `release:notes`
   fetches `release-cli` from below -- see that job's entry for why.
2. **`release:crates`** -- `cargo publish` for `xqvm` → `xqasm`,
   in topological order. Fires automatically once
   `release:validate` passes.
3. **`release:pypi`** -- `maturin build` + `twine upload` (OIDC) for
   `xquad`. Fires automatically once `release:crates` passes
   (`needs:` enforces ordering so PyPI cannot run before crates.io).
4. **`release:notes`** -- publishes the GitLab Release page, titled
   `vX.Y.Z` (`make release-page`): the summary from the tag message,
   the packages and install line, and the changelog git-cliff renders
   from the conventional-commit history, scoped to the range between
   this tag and its nearest release predecessor, so the page carries
   exactly this release's own section rather than every release
   reachable from history. Fails, publishing nothing, if a ticket id
   reaches the page. Skipped entirely on a prerelease tag (see
   "Release candidates" above). Runs after `release:pypi` so the announcement
   page goes live only once all artefacts are on the registries. It
   fetches `release-cli` from the same `RELEASE_CLI_URL` that
   `release:validate` probes on every pipeline, so a 404 or an
   unreachable registry now surfaces on a merge request instead of
   here, last in the tag-only publish chain. It is also the last job,
   so artefacts are already live and a re-run is safe.
5. **`docs:publish`** -- publishes the book this tag carries, on a
   release tag only. `main` is a working branch, so the published book
   always describes the latest release. The developer portal serves the
   book, so the job starts the portal's pipeline by posting to
   `PORTAL_TRIGGER_URL`, and the portal converts the pages at the newest
   release tag whose `docs:build` passed. The new book is live within
   about five minutes of that pipeline finishing.

   `PORTAL_TRIGGER_URL` is a project CI/CD variable, masked and
   protected: the URL of a pipeline trigger on the portal's `main`,
   token included. It has to exist before the v0.8.0 tag, the first
   release that reads it. Without it the job fails and the portal keeps
   serving the previous release's book until its next pipeline on
   `main`. Create the variable and retry the job.

Watch the pipeline. If `release:pypi` fails, rerun only that job:
`twine upload --skip-existing` makes a re-run a no-op for anything
already on PyPI. If `release:crates` fails partway, do **not** simply
rerun it -- cargo has no `--skip-existing`, so the retry dies on the
first crate it already published; publish the remaining crates by
hand from the tagged commit instead. Do not retag unless the failure
was a version mistake.
If `release:validate` fails, no registry has been touched; fix the
underlying issue, force-push to the tag's commit (or move the tag),
and rerun the pipeline.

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

`release:notes` publishes the GitLab Release `vX.Y.Z`. Its top is the
release summary: the text between the `release-notes:start` and
`release-notes:end` markers of the release merge request, which
`release:auto-tag` copied into the annotated tag at merge, so editing
the merge request afterwards changes nothing. Below it come the
packages, the install line, the documentation link, the changelog
folded into `<details>`, and the diff link to the previous release.
A merge request merged without a summary still tags and publishes, with
this in the summary's place; so does one whose summary names a ticket
id, because the tag is public and the packages publish before the page
is checked:

> **Release summary missing.** This page was published without its
> summary. Maintainers: add it by hand (RELEASING.md, "Release page").

CI publishes to GitLab only. The GitHub mirror carries the tag to
`QuipNetwork/xquad` and creates the GitHub release from the GitLab page,
title and body, with nothing to run; it has taken 40 to 50 minutes
after the tag. Check it with `gh release view vX.Y.Z -R QuipNetwork/xquad`.

To fix a page -- the placeholder, an entry that should not be listed,
or a `release:notes` that failed on a ticket id or on a lightweight
tag, which carries no summary -- build it again with the
summary in a file, edit what remains, and replace the GitLab release
with a token that can edit releases:

```sh
make release-page VERSION=vX.Y.Z SUMMARY=summary.md > page.md
# edit page.md; if an entry is dropped, lower the count in <summary>
jq -n --rawfile d page.md '{name: "vX.Y.Z", description: $d}' \
  | glab api -X PUT "projects/quip.network%2Fxquad/releases/vX.Y.Z" \
      -H "Content-Type: application/json" --input -
```

When `release:notes` failed, there is no release to replace yet: create
it with `glab release create vX.Y.Z --name vX.Y.Z --notes-file page.md`.
Fix GitLab before the mirror runs and GitHub picks up the fixed page.
After that, compare the two, and if GitHub still shows the old page,
update it with
`gh release edit vX.Y.Z -R QuipNetwork/xquad --notes-file page.md`.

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
- **`release:pypi` runs but `pip install xquad` still fails:** PyPI
  index propagation can take a few minutes for the *first* release of
  a new package name. Retry after 5 min before digging further.
- **`release:validate` is green but the publish jobs still fail on the
  tag:** `release:validate` runs in check mode and needs no registry
  token on any ref, so a green run there does not prove the publish
  jobs have what they need. `CARGO_REGISTRY_TOKEN` is a masked,
  **protected** project variable, so it is exposed only on protected
  refs -- an MR pipeline never sees it. The PyPI OIDC `id_tokens` are
  minted only for `release:pypi`, the one job carrying `environment:
  release`, which is itself restricted to protected `v*` tags. Check
  that `CARGO_REGISTRY_TOKEN` has `Protected: yes`, that the tag
  matches the protected `v*` pattern, and that the `xquad` PyPI
  project's Trusted Publisher lists `env = release`.
- **`release:crates` and `release:pypi` never start on the tag:** both
  wait on `release:macos-wheels`, which needs a runner from the
  `[macos, arm64]` pool. A pending job there means no Mac in the pool is
  online; nothing has been published to either registry. GitLab fails a
  job that stays pending with no runner, and CI retries it twice. If it
  has failed by the time a Mac is back, retry `release:macos-wheels` by
  hand and the chain continues.
- **`release:macos-wheels` fails on the tag with `Rosetta is not
  installed`:** the runner that took the job cannot run the x86_64
  wheel, and a tag does not publish a wheel it has not checked. Retry
  the job so another Mac takes it, or install Rosetta on that runner
  (`softwareupdate --install-rosetta`).
- **`release:pypi` fails before uploading with `expected one xquad wheel
  tagged ...`:** `dist/` was not exactly the sdist and the four release
  wheels, so nothing was uploaded. A missing macOS tag usually means
  `release:macos-wheels`' artifact did not arrive: retry that job, then
  `release:pypi`.

## What this pipeline does *not* do yet

- **Windows prebuilt wheels.** `pip install xquad` ships prebuilt
  abi3 wheels (CPython >= 3.13) for Linux x86_64 and aarch64 and for
  macOS arm64 and x86_64. Windows users can still install from PyPI --
  pip falls back to the published sdist and builds `xqffi` from
  source, which requires a Rust toolchain (rustc >= 1.85).
- **Automated version selection.** `make set-version` writes every site,
  but which version comes next, and regenerating the three lockfiles
  after it, are still by hand.
- **Signed tags + signed artefacts.** Tags are expected to be git-
  signed (`git tag -s`); crates.io / PyPI artefact signing (sigstore
  cosign, PEP 740) is not wired. Tracked separately.
