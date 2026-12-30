# Install XQuad

This page installs XQuad, confirms the install works, and gets the
runnable examples this book uses. It also covers what a GPU or QPU solver
needs beyond the base install. [First Problem](first-problem.md) picks up
from here with a real run.

## Install

[Platforms](#platforms), below, lists the prebuilt wheels for each
platform and what a build from source needs where there are none.

Install XQuad into a project environment first: a virtual environment,
or a `uv` project.

```sh
python -m venv .venv && source .venv/bin/activate
pip install xquad
# or, in a uv project:
uv add xquad
```

For the `xquad` command alone, outside any project, install it as a
`uv` tool:

```sh
uv tool install xquad
```

On macOS, a user install (`pip install --user`, or pip falling back to
one) puts the `xquad` command in `~/Library/Python/3.x/bin`, which is
not on `PATH`; `python -m xquad` runs the same command without it.

## Platforms

XQuad needs Python 3.13 or later. Two of its own packages are native
extensions built from Rust: `xquad` itself, for the `xqffi` bindings, and
`quip-signer`, which signs Quip Network transactions. On Python 3.13,
where both have a prebuilt wheel, the install needs no Rust:

| Platform | `xquad` wheel | `quip-signer` wheel | Notes |
|---|---|---|---|
| Linux x86_64 | yes, glibc 2.27 or later | yes, glibc 2.17 or later | |
| Linux aarch64 | yes, glibc 2.27 or later | yes, glibc 2.17 or later | |
| macOS, Apple Silicon | yes, macOS 11 or later | yes, macOS 11 or later | |
| macOS, Intel | yes, macOS 10.13 or later | yes, macOS 10.12 or later | |
| Windows, under WSL2 | the Linux wheel | the Linux wheel | Recommended on Windows. |
| Windows, native | none, builds from source | none, builds from source | Needs Rust 1.85 or later and the MSVC Build Tools; tested in CI. |

On Python 3.14, two Rust dependencies of `substrate-interface`,
`py-bip39-bindings` and `py-ed25519-zebra-bindings`, have no prebuilt
wheel yet outside Linux x86_64, so the install builds them from source
and needs Rust on macOS and Linux aarch64 as well.

On native Windows, `pip install xquad` builds both packages from their
source distributions. The build needs a [Rust toolchain](https://rustup.rs/)
and the MSVC Build Tools (the C++ workload of the Build Tools for Visual
Studio), which Rust links with. When no Rust is installed, the build
backend, `maturin`, downloads a temporary Rust toolchain (about 650 MB) and
builds with it. It cannot install the MSVC Build Tools, so without them
the build fails when it links. Set `MATURIN_NO_INSTALL_RUST=1` to make a
missing Rust an error instead of a download.

## Verify the Install

`xquad --version` prints the installed version, confirming the command
is on `PATH` and runs. If your shell reports `xquad: command not found`,
that Python environment's script directory is not on `PATH`; `python -m
xquad --version` runs the same command without it. Importing the
umbrella package confirms the Python API:

```sh
$ python -c "import xquad; print('ok')"
ok
```

## Get the Examples

Every `uv run python examples/...` command in this book, including on
the next page, runs against a checkout of this repository -- the
examples are not part of any published package, so `pip install` above
does not put them on disk. Get one and set up the
Python project once:

```sh
git clone https://github.com/QuipNetwork/xquad.git
cd xquad
make deps-py
```

`make deps-py` needs [`uv`](https://docs.astral.sh/uv/getting-started/installation/)
and a [Rust toolchain](https://rustup.rs/), which builds the `xqffi`
extension from source. It
installs the repository's `xquad` project editable, with the repository
root on `sys.path`, so
`uv run python examples/<name>/runner.py` then works from the repository
root -- the same command every example and cookbook page in this book
uses.

## GPU and QPU Install Prerequisites

The base install runs CPU simulated annealing, through `xqsa`'s `cpu`
backend, and the Quip network solver, which needs a `QUIP_RPC_URL` and a
configured signer; see [Quip Network](../solving/quip-network.md) for
what that solver does. Every other solver -- a local GPU or a real D-Wave
QPU -- needs an extra on top, and the extra needs hardware or credentials
this page cannot install for you. The `xquad` distribution defines three
extras, in the repository's root `pyproject.toml`:

- `cuda` -- `cupy-cuda12x>=13.0`, `nvidia-cuda-nvrtc-cu12`, and
  `nvidia-cuda-runtime-cu12`, for a local NVIDIA GPU.
- `dwave` -- `dwave-system>=1.0`, for the real D-Wave QPU.
- `metal` -- `pyobjc-framework-Metal>=11.0`, marked `sys_platform ==
  'darwin'`, for a local Apple GPU. The marker means `pip install
  xquad[metal]` succeeds on Linux and installs nothing.

The only extra this page can fully specify is `[dwave]`: it needs a D-Wave
Leap account and a `DWAVE_API_TOKEN`, and `dwave ping` confirms both. A
local GPU (`[cuda]` or `[metal]`) is another option; see [Local
Solvers](../solving/local.md#driver-prerequisites) for those two extras
and their driver checks.

Install one with `pip install "xquad[cuda]"`, `xquad[metal]` or
`xquad[dwave]`; extras are composable:
`pip install "xquad[cuda,dwave]"`.

A missing extra does not break the base install: `import xqsa` never
fails just because an optional extra is absent. Only constructing the
solver class that needs it does, raising `ImportError` with a
`pip install xquad[...]` hint naming the extra to add.

Per-solver parameters, driver-level troubleshooting, and what a QPU
result contains that a CPU one does not are covered in
[Solving Overview](../solving/), [Local Solvers](../solving/local.md),
and [D-Wave QPU](../solving/dwave-qpu.md). This section only covers what
to install before you get there.

## Where to Go From Here

- **[First Problem](first-problem.md)** -- run a complete problem end to
  end and get a real answer back.
- **[What Happened](what-happened.md)** -- the explanation of what that
  run just did.
- **[XQVM Reference](../xqvm/)** -- a minimal hand-written
  `.xqasm` program, if you want to see the machine underneath before
  running anything larger.
- **[Toolchain Map](../concepts/)** -- the pieces XQuad is built
  from, and how they hand off to each other.
