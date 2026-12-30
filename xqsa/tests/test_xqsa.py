# Copyright (C) 2026 Postquant Labs Incorporated
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU Affero General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU Affero General Public License for more details.
#
# You should have received a copy of the GNU Affero General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# SPDX-License-Identifier: AGPL-3.0-or-later

"""
Tests for the XQSA solver package.
"""

import functools
import os
import sys
import types
from unittest.mock import MagicMock

import numpy as np
import pytest

# True in CI (GitLab/GitHub set CI). Hardware tests must run and hard-fail on a
# misconfigured CI environment rather than skip silently; locally they skip when
# the device/dependency is absent (no developer has every backend).
_IN_CI = os.environ.get("CI") is not None

dimod = pytest.importorskip("dimod", reason="dwave-samplers / dimod not installed")

from xqffi.vm import ArithmeticOverflow, Domain, XqmxModel, XqmxSample
from xqsa import SOLVERS, Solver, SolverCPU, SolverDWave, SolverGPU, SolverResult, build_solver
from xqsa.solver import model_to_bqm, sample_to_xqmx

_cuda = functools.partial(SolverGPU, engine="cuda")
_metal = functools.partial(SolverGPU, engine="metal")

I64_MAX = 2**63 - 1

# ---------------------------------------------------------------------------
# SolverResult
# ---------------------------------------------------------------------------


class TestSolverResult:
    """Tests for the SolverResult dataclass."""

    def test_construction(self) -> None:
        """SolverResult stores sample, energy, timing, metadata."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        result = SolverResult(sample=sample, energy=-5, timing=0.1, metadata={"k": "v"})
        assert result.sample is sample
        assert result.energy == -5
        assert result.timing == 0.1
        assert result.metadata == {"k": "v"}

    def test_frozen(self) -> None:
        """SolverResult is immutable."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        result = SolverResult(sample=sample, energy=0, timing=0.0)
        with pytest.raises(AttributeError):
            result.energy = 1

    def test_default_metadata(self) -> None:
        """Metadata defaults to empty dict."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        result = SolverResult(sample=sample, energy=0, timing=0.0)
        assert result.metadata == {}


# ---------------------------------------------------------------------------
# Solver ABC
# ---------------------------------------------------------------------------


class TestSolver:
    """Tests for the Solver base class."""

    def test_cannot_instantiate(self) -> None:
        """Solver needs an implementation, so it cannot be built bare."""
        with pytest.raises(TypeError):
            Solver()

    def test_validate_rejects_sample_mode(self) -> None:
        """_validate_model rejects a sample passed as a model."""

        solver = SolverCPU()
        sample = XqmxSample.default(Domain.BINARY, 2)
        with pytest.raises(ValueError, match="XqmxModel"):
            solver._validate_model(sample)

    def test_validate_rejects_integer_domain(self) -> None:
        """_validate_model rejects INTEGER domain."""

        solver = SolverCPU()
        model = XqmxModel.integer(2, 3)
        with pytest.raises(ValueError, match="integer"):
            solver._validate_model(model)

    def test_validate_accepts_binary_model(self) -> None:
        """_validate_model accepts BINARY MODEL."""

        solver = SolverCPU()
        model = XqmxModel.binary(2)
        solver._validate_model(model)  # should not raise

    def test_validate_accepts_spin_model(self) -> None:
        """_validate_model accepts SPIN MODEL."""

        solver = SolverCPU()
        model = XqmxModel.spin(2)
        solver._validate_model(model)  # should not raise

    def test_recompute_energy_raises_past_the_i64_range(self) -> None:
        """_recompute_energy propagates ArithmeticOverflow.

        `Solver._recompute_energy` is the authoritative energy for all five
        backends, and its contract narrowed: it now raises where 0.3.2
        returned a value. `git grep ArithmeticOverflow -- xqsa/` returned
        nothing, so no test anywhere pinned the raise and a backend that
        started swallowing it would go unnoticed.

        The sorted fold reaches I64_MAX + 5 before the -10 term could bring
        the total back to the representable I64_MAX - 5, so the exactly
        correct answer is one the solver may no longer report.
        """

        model = XqmxModel.binary(3)
        model.set_linear(0, I64_MAX)
        model.set_linear(1, 5)
        model.set_linear(2, -10)

        sample = XqmxSample.default(Domain.BINARY, 3)
        for i in range(3):
            sample.set_linear(i, 1)

        with pytest.raises(ArithmeticOverflow):
            SolverCPU()._recompute_energy(model, sample)


# ---------------------------------------------------------------------------
# SolverCPU
# ---------------------------------------------------------------------------


class TestSolverCPU:
    """Tests for the DWave CPU simulated annealing solver."""

    def test_default_params(self) -> None:
        """SolverCPU stores default parameters."""
        solver = SolverCPU()
        assert solver._impl.defaults["num_reads"] == 100
        assert solver._impl.defaults["num_sweeps"] == 1000
        assert solver._impl.defaults["num_sweeps_per_beta"] == 1
        assert solver._impl.defaults["beta_range"] is None
        assert solver._impl.defaults["seed"] is None

    def test_custom_params(self) -> None:
        """SolverCPU accepts custom parameters."""
        solver = SolverCPU(num_reads=50, num_sweeps=500, num_sweeps_per_beta=5, seed=42)
        assert solver._impl.defaults["num_reads"] == 50
        assert solver._impl.defaults["num_sweeps"] == 500
        assert solver._impl.defaults["num_sweeps_per_beta"] == 5
        assert solver._impl.defaults["seed"] == 42

    def test_solve_trivial_binary(self) -> None:
        """Solve a trivial 2-variable QUBO: minimize x0 + x1."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.sample, XqmxSample)
        assert isinstance(result.sample, XqmxSample)
        assert result.sample.size == 2
        assert result.energy == 0
        assert isinstance(result.energy, int)
        assert result.timing > 0.0
        assert result.metadata["reads"] == 10
        assert result.metadata["seed"] == 42
        assert "num_sweeps" in result.metadata["params"]

    def test_solve_antiferromagnetic(self) -> None:
        """Solve x0*x1 with positive coupling: optimal is x0 != x1."""
        model = XqmxModel.binary(2)
        model.set_quad(0, 1, 1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        x0 = result.sample.get_linear(0)
        x1 = result.sample.get_linear(1)
        assert x0 * x1 == 0  # at least one must be 0

    def test_solve_preserves_grid(self) -> None:
        """Solver preserves rows/cols from the model."""
        model = XqmxModel.binary(4, rows=2, cols=2)
        model.set_linear(0, 1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert result.sample.rows == 2
        assert result.sample.cols == 2

    def test_solve_rejects_sample_mode(self) -> None:
        """Solve rejects a sample passed as a model."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        solver = SolverCPU()
        with pytest.raises(ValueError, match="XqmxModel"):
            solver.solve(sample)

    def test_kwargs_override(self) -> None:
        """Per-call kwargs override constructor defaults."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = SolverCPU(num_reads=100, seed=1)
        result = solver.solve(model, num_reads=5, seed=99)

        assert result.metadata["reads"] == 5
        assert result.metadata["seed"] == 99
        assert result.metadata["params"]["num_sweeps"] == 1000

    def test_energy_matches_model_energy(self) -> None:
        """Solver-reported energy matches model.energy."""
        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, -3)
        model.set_quad(0, 1, 5)

        solver = SolverCPU(num_reads=50, num_sweeps=500, seed=42)
        result = solver.solve(model)

        expected_energy = model.energy(result.sample)
        assert result.energy == expected_energy
        assert isinstance(result.energy, int)

    def test_solve_ising_basic(self) -> None:
        """Solve a trivial Ising model: minimize -s0 - s1 (ground state: +1, +1)."""
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.energy, int)
        assert result.sample.size == 2
        for i in range(2):
            assert result.sample.get_linear(i) in (-1, 1)

    def test_beta_range_passthrough(self) -> None:
        """beta_range is recorded in result metadata."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model, beta_range=(0.1, 5.0))

        assert result.metadata["params"]["beta_range"] == (0.1, 5.0)

    def test_num_reads_validation(self) -> None:
        """num_reads < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = SolverCPU()
        with pytest.raises(ValueError, match="num_reads"):
            solver.solve(model, num_reads=0)

    def test_num_sweeps_validation(self) -> None:
        """num_sweeps < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = SolverCPU()
        with pytest.raises(ValueError, match="num_sweeps"):
            solver.solve(model, num_sweeps=0)

    def test_num_sweeps_per_beta_validation(self) -> None:
        """num_sweeps_per_beta < 1 raises, and indivisible counts raise."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = SolverCPU()
        with pytest.raises(ValueError, match="num_sweeps_per_beta"):
            solver.solve(model, num_sweeps_per_beta=0)
        # Local validation keeps this message independent of upstream wording.
        with pytest.raises(ValueError, match="divisible"):
            solver.solve(model, num_sweeps=100, num_sweeps_per_beta=7)
        with pytest.raises(ValueError, match="must be an int, got float"):
            solver.solve(model, num_sweeps_per_beta=2.5)

    def test_num_sweeps_per_beta_run(self) -> None:
        """num_sweeps_per_beta > 1 solves and is recorded in metadata."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = SolverCPU(num_reads=10, num_sweeps=100, num_sweeps_per_beta=10, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["num_sweeps_per_beta"] == 10
        assert result.metadata["params"]["num_betas"] == 10

    def test_model_to_bqm_qubo(self) -> None:
        """model_to_bqm produces correct BQM for a QUBO model."""
        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, 3)
        model.set_quad(0, 2, 3)

        bqm = model_to_bqm(model)

        assert bqm.vartype is dimod.BINARY
        assert len(bqm.variables) == 3
        assert bqm.get_linear(0) == pytest.approx(-2.0)
        assert bqm.get_linear(1) == pytest.approx(3.0)
        assert bqm.get_quadratic(0, 2) == pytest.approx(3.0)

    def test_model_to_bqm_ising(self) -> None:
        """model_to_bqm produces correct BQM for an Ising model."""
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_quad(0, 1, 2)

        bqm = model_to_bqm(model)

        assert bqm.vartype is dimod.SPIN
        assert bqm.get_linear(0) == pytest.approx(-1.0)
        assert bqm.get_quadratic(0, 1) == pytest.approx(2.0)

    def test_sample_to_xqmx(self) -> None:
        """sample_to_xqmx converts a raw sample dict to an XQMX sample."""
        model = XqmxModel.binary(3, rows=1, cols=3)

        sample = sample_to_xqmx(model, {0: 1, 1: 0, 2: 1})

        assert isinstance(sample, XqmxSample)
        assert sample.size == 3
        assert sample.rows == 1
        assert sample.cols == 3
        assert sample.get_linear(0) == 1
        assert sample.get_linear(1) == 0
        assert sample.get_linear(2) == 1


# ---------------------------------------------------------------------------
# SolverDWave
# ---------------------------------------------------------------------------


@pytest.fixture
def mock_dwave_system(monkeypatch):
    """Inject a fake dwave.system module to avoid hardware dependency in tests."""
    mock_first = MagicMock()
    mock_first.sample = {0: 0, 1: 0}
    mock_first.energy = 0.0
    mock_first.num_occurrences = 1

    mock_sampleset = MagicMock()
    mock_sampleset.first = mock_first
    mock_sampleset.info = {"timing": {"qpu_sampling_time": 1000}}

    mock_composite = MagicMock()
    mock_composite.sample.return_value = mock_sampleset

    mock_raw = MagicMock()
    mock_raw.solver.id = "Advantage_system5.4"

    fake_dwave_system = types.ModuleType("dwave.system")
    fake_dwave_system.DWaveSampler = MagicMock(return_value=mock_raw)
    fake_dwave_system.EmbeddingComposite = MagicMock(return_value=mock_composite)

    fake_dwave = types.ModuleType("dwave")
    fake_dwave.system = fake_dwave_system

    monkeypatch.setitem(sys.modules, "dwave", fake_dwave)
    monkeypatch.setitem(sys.modules, "dwave.system", fake_dwave_system)

    return {
        "dwave_system": fake_dwave_system,
        "composite": mock_composite,
        "raw": mock_raw,
        "sampleset": mock_sampleset,
        "first": mock_first,
    }


class TestSolverDWave:
    """Tests for the D-Wave QPU solver (hardware mocked)."""

    def test_default_params(self, mock_dwave_system, monkeypatch) -> None:
        """SolverDWave stores default parameters."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        solver = SolverDWave()
        assert solver._impl.defaults["num_reads"] == 100
        assert solver._impl.defaults["annealing_time"] == 20

    def test_custom_params(self, mock_dwave_system, monkeypatch) -> None:
        """SolverDWave accepts custom parameters."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        solver = SolverDWave(num_reads=50, annealing_time=100)
        assert solver._impl.defaults["num_reads"] == 50
        assert solver._impl.defaults["annealing_time"] == 100

    def test_solve_binary(self, mock_dwave_system, monkeypatch) -> None:
        """Solve a trivial 2-variable QUBO with mocked sampler."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = SolverDWave()
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.sample, XqmxSample)
        assert isinstance(result.sample, XqmxSample)
        assert result.energy == 0  # x0=0, x1=0 -> energy 0
        assert isinstance(result.energy, int)
        assert result.timing >= 0.0
        assert result.metadata["seed"] is None
        assert result.metadata["params"]["solver"] == "Advantage_system5.4"
        assert result.metadata["params"]["qpu_timing"] == {"qpu_sampling_time": 1000}

    def test_solve_spin(self, mock_dwave_system, monkeypatch) -> None:
        """Solve a 2-variable Ising model with mocked sampler."""
        mock_dwave_system["first"].sample = {0: -1, 1: -1}
        mock_dwave_system["first"].energy = -2.0
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = SolverDWave()
        result = solver.solve(model)

        assert isinstance(result.sample, XqmxSample)
        # _recompute_energy: -1*(-1) + -1*(-1) = -2
        expected = model.energy(result.sample)
        assert result.energy == expected
        assert isinstance(result.energy, int)

    def test_solve_kwargs_override(self, mock_dwave_system, monkeypatch) -> None:
        """Per-call kwargs override constructor defaults."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        model = XqmxModel.binary(2)

        solver = SolverDWave(num_reads=100, annealing_time=20)
        result = solver.solve(model, num_reads=50, annealing_time=40)

        assert result.metadata["reads"] == 50
        assert result.metadata["params"]["annealing_time"] == 40

    def test_solve_rejects_sample_mode(self, mock_dwave_system, monkeypatch) -> None:
        """SolverDWave raises ValueError for a sample passed as a model."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        sample = XqmxSample.default(Domain.BINARY, 2)
        solver = SolverDWave()
        with pytest.raises(ValueError, match="XqmxModel"):
            solver.solve(sample)

    def test_missing_token_raises(self, mock_dwave_system, monkeypatch) -> None:
        """ValueError raised when token absent from constructor and env."""
        monkeypatch.delenv("DWAVE_API_TOKEN", raising=False)
        with pytest.raises(ValueError, match="DWAVE_API_TOKEN"):
            SolverDWave()

    def test_token_from_env(self, mock_dwave_system, monkeypatch) -> None:
        """Token resolved from DWAVE_API_TOKEN env var."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "env-token")
        SolverDWave()
        call_kwargs = mock_dwave_system["dwave_system"].DWaveSampler.call_args.kwargs
        assert call_kwargs["token"] == "env-token"

    def test_missing_dwave_system_raises(self, monkeypatch) -> None:
        """ImportError with install hint when dwave-system is not installed."""
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        monkeypatch.setitem(sys.modules, "dwave", None)
        monkeypatch.setitem(sys.modules, "dwave.system", None)
        with pytest.raises(ImportError, match="pip install xquad"):
            SolverDWave()


# ---------------------------------------------------------------------------
# SolverGPU (CUDA engine) -- mocked tests (no GPU required, runs everywhere)
# ---------------------------------------------------------------------------

# Python mirrors of the CUDA device RNG in xqsa.inprocess.cuda._RNG_PRELUDE
# (QUI-705). Constants and update order must match the kernel bit-for-bit;
# the fake kernel below consumes these so the mocked solve reproduces the
# device sampling stream exactly.
_MASK64 = (1 << 64) - 1


def _splitmix64(x: int) -> int:
    x = (x + 0x9E3779B97F4A7C15) & _MASK64
    x = ((x ^ (x >> 30)) * 0xBF58476D1CE4E5B9) & _MASK64
    x = ((x ^ (x >> 27)) * 0x94D049BB133111EB) & _MASK64
    return x ^ (x >> 31)


def _seed_for_replica(base_seed: int, rid: int) -> int:
    s = _splitmix64(base_seed ^ ((0x9E3779B97F4A7C15 * (rid + 1)) & _MASK64))
    return s if s != 0 else 1


def _xorshift64(state: int) -> int:
    x = state
    x ^= (x << 13) & _MASK64
    x ^= x >> 7
    x ^= (x << 17) & _MASK64
    return x


def _rand_unit(state: int) -> tuple[float, int]:
    state = _xorshift64(state)
    return (state >> 11) / 9007199254740992.0, state


@pytest.fixture
def mock_cupy_env(monkeypatch):
    """Inject a fake cupy module backed by numpy for CI without GPU."""
    import types as _types

    fake_cupy = _types.ModuleType("cupy")
    fake_cupy.float64 = np.float64
    fake_cupy.int32 = np.int32
    fake_cupy.asarray = np.asarray
    fake_cupy.asnumpy = np.asarray
    fake_cupy.zeros = np.zeros
    fake_cupy.abs = np.abs
    fake_cupy.max = np.max

    fake_runtime = _types.ModuleType("cupy.cuda.runtime")
    fake_runtime.getDeviceCount = lambda: 1

    class _FakeDevice:
        @property
        def mem_info(self):
            # (free, total) -- 8 GB fake GPU for test purposes.
            return (8 * 1024**3, 8 * 1024**3)

        def synchronize(self):
            pass

    fake_cuda = _types.ModuleType("cupy.cuda")
    fake_cuda.runtime = fake_runtime
    fake_cuda.Device = _FakeDevice
    fake_cupy.cuda = fake_cuda

    fake_random = _types.ModuleType("cupy.random")
    fake_random.default_rng = np.random.default_rng
    fake_cupy.random = fake_random

    def _make_sa_kernel(name):
        """Return a callable that simulates SA on CPU via numpy."""

        def _kernel(grid, block, args):
            h, J, samples, energies, betas, n_val, ns_val, base_seed = args
            n = int(n_val)
            num_sweeps = int(ns_val)
            num_reads = samples.shape[0]
            is_binary = name == "sa_binary"

            for rid in range(num_reads):
                x = samples[rid]
                rng_state = _seed_for_replica(int(base_seed), rid)
                energy = 0.0
                if is_binary:
                    for i in range(n):
                        if x[i] == 0:
                            continue
                        energy += h[i]
                        for j in range(i + 1, n):
                            if x[j] == 0:
                                continue
                            energy += J[i, j]
                else:
                    for i in range(n):
                        energy += h[i] * float(x[i])
                        for j in range(i + 1, n):
                            energy += J[i, j] * float(x[i]) * float(x[j])

                for sweep in range(num_sweeps):
                    beta = float(betas[sweep])

                    for i in range(n):
                        if is_binary:
                            local = h[i]
                            for j in range(n):
                                if j == i:
                                    continue
                                local += J[i, j] * float(x[j])
                            delta_e = local * float(1 - 2 * x[i])
                        else:
                            local = h[i]
                            for j in range(n):
                                if j == i:
                                    continue
                                local += J[i, j] * float(x[j])
                            delta_e = -2.0 * float(x[i]) * local

                        r, rng_state = _rand_unit(rng_state)
                        if delta_e <= 0.0 or r < np.exp(-delta_e * beta):
                            if is_binary:
                                x[i] = 1 - x[i]
                            else:
                                x[i] = -x[i]
                            energy += delta_e

                energies[rid] = energy

        return _kernel

    fake_cupy.RawKernel = lambda code, name: _make_sa_kernel(name)

    monkeypatch.setitem(sys.modules, "cupy", fake_cupy)
    monkeypatch.setitem(sys.modules, "cupy.cuda", fake_cuda)
    monkeypatch.setitem(sys.modules, "cupy.cuda.runtime", fake_runtime)
    monkeypatch.setitem(sys.modules, "cupy.random", fake_random)

    return fake_cupy


class TestSolverGPUCudaMocked:
    """Tests for SolverGPU (CUDA engine) with mocked CuPy (no GPU required)."""

    def test_solve_trivial_binary_mocked(self, mock_cupy_env) -> None:
        """Solve trivial QUBO through mocked pipeline."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert result.energy == 0
        assert result.energy == model.energy(result.sample)

    def test_solve_trivial_spin_mocked(self, mock_cupy_env) -> None:
        """Solve trivial Ising through mocked pipeline."""
        _Solver = _cuda

        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _Solver(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert result.energy == -2
        assert result.energy == model.energy(result.sample)

    def test_energy_matches_model_energy_mocked(self, mock_cupy_env) -> None:
        """Solver-reported energy matches model.energy (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, -3)
        model.set_quad(0, 1, 5)

        solver = _Solver(num_reads=50, num_sweeps=500, seed=42)
        result = solver.solve(model)

        assert result.energy == model.energy(result.sample)
        assert isinstance(result.energy, int)

    def test_kwargs_override_mocked(self, mock_cupy_env) -> None:
        """Per-call kwargs override constructor defaults (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=100, seed=1)
        result = solver.solve(model, num_reads=5, seed=99)

        assert result.metadata["reads"] == 5
        assert result.metadata["seed"] == 99

    def test_metadata_schema_mocked(self, mock_cupy_env) -> None:
        """Metadata has exactly {seed, reads, params} keys (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert set(result.metadata.keys()) == {"seed", "reads", "params"}
        assert set(result.metadata["params"].keys()) == {
            "algorithm",
            "engine",
            "num_sweeps",
            "num_sweeps_per_beta",
            "num_betas",
            "beta_range",
            "beta_schedule_type",
            "raw_energy",
        }

    def test_missing_cupy_raises(self, monkeypatch) -> None:
        """ImportError with install hint when cupy is not installed."""
        monkeypatch.setitem(sys.modules, "cupy", None)
        with pytest.raises(ImportError, match="pip install xquad"):
            _Solver = _cuda

            _Solver()

    def test_gpu_not_found(self, mock_cupy_env, monkeypatch) -> None:
        """RuntimeError when no GPU is detected."""
        mock_cupy_env.cuda.runtime.getDeviceCount = lambda: 0
        with pytest.raises(RuntimeError, match="No NVIDIA CUDA GPU"):
            _Solver = _cuda

            _Solver()

    def test_compute_beta_schedule_mocked(self, mock_cupy_env) -> None:
        """_compute_beta_schedule returns num_betas float64 points for both types."""
        _Solver = _cuda

        solver = _Solver()
        for schedule_type in ("geometric", "linear"):
            schedule = solver._impl._compute_beta_schedule(20, (0.05, 5.0), schedule_type)
            assert schedule.shape == (20,)
            assert schedule.dtype == np.float64

    def test_compute_beta_schedule_linear_bit_identical_mocked(self, mock_cupy_env) -> None:
        """The linear schedule reproduces the retired in-kernel ramp bit-for-bit."""
        _Solver = _cuda

        solver = _Solver()
        schedule = solver._impl._compute_beta_schedule(200, (0.05, 5.0), "linear")
        expected = 0.05 + (5.0 - 0.05) * (np.arange(200, dtype=np.float64) / np.float64(199))
        np.testing.assert_array_equal(schedule, expected)

    def test_compute_beta_schedule_single_level_mocked(self, mock_cupy_env) -> None:
        """A single temperature level anneals at beta_end (coldest quench)."""
        _Solver = _cuda

        solver = _Solver()
        for schedule_type in ("geometric", "linear"):
            schedule = solver._impl._compute_beta_schedule(1, (0.05, 5.0), schedule_type)
            assert schedule.shape == (1,)
            assert schedule[0] == np.float64(5.0)

    def test_num_sweeps_per_beta_validation_mocked(self, mock_cupy_env) -> None:
        """num_sweeps_per_beta < 1 raises, and indivisible counts raise (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match="num_sweeps_per_beta"):
            _Solver().solve(model, num_sweeps_per_beta=0)
        with pytest.raises(ValueError, match="divisible"):
            _Solver().solve(model, num_sweeps=200, num_sweeps_per_beta=7)
        with pytest.raises(ValueError, match="must be an int"):
            _Solver().solve(model, num_sweeps_per_beta=2.0)

    def test_range_errors_carry_offending_value_mocked(self, mock_cupy_env) -> None:
        """num_reads / num_sweeps range errors name the rejected value (QUI-685)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match=r"num_reads must be >= 1, got 0"):
            _Solver().solve(model, num_reads=0)
        with pytest.raises(ValueError, match=r"num_sweeps must be >= 1, got -3"):
            _Solver().solve(model, num_sweeps=-3)

    def test_beta_schedule_type_validation_mocked(self, mock_cupy_env) -> None:
        """Unsupported beta_schedule_type raises in constructor and solve (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match="beta_schedule_type"):
            _Solver(beta_schedule_type="exponential")
        with pytest.raises(ValueError, match="beta_schedule_type"):
            _Solver().solve(model, beta_schedule_type="exponential")

    def test_num_sweeps_per_beta_run_mocked(self, mock_cupy_env) -> None:
        """num_sweeps_per_beta > 1 solves and records the schedule split (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(num_reads=10, num_sweeps=200, num_sweeps_per_beta=10, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["num_sweeps"] == 200
        assert result.metadata["params"]["num_sweeps_per_beta"] == 10
        assert result.metadata["params"]["num_betas"] == 20
        assert result.metadata["params"]["beta_schedule_type"] == "linear"

    @staticmethod
    def _capture_kernel_args(solver) -> dict:
        """Shadow the cached binary kernel with a wrapper that records call args."""
        captured: dict = {}
        real_kernel = solver._impl._binary_kernel

        def wrapper(grid, block, args):
            captured["grid"] = grid
            captured["block"] = block
            captured["args"] = args
            return real_kernel(grid, block, args)

        solver._impl.__dict__["_binary_kernel"] = wrapper
        return captured

    def test_launch_shape_parallel_reduction_mocked(self, mock_cupy_env) -> None:
        """Each replica's block launches _THREADS_PER_REPLICA threads (QUI-852)."""
        from xqsa.inprocess.cuda import _THREADS_PER_REPLICA

        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=7, num_sweeps=10, seed=1)
        captured = self._capture_kernel_args(solver)
        solver.solve(model)

        assert captured["grid"] == (7,)
        assert captured["block"] == (_THREADS_PER_REPLICA,)
        assert _THREADS_PER_REPLICA == 256

    def test_num_sweeps_per_beta_schedule_buffer_mocked(self, mock_cupy_env) -> None:
        """The kernel receives a per-sweep buffer holding each level for N sweeps.

        Verifies the divide semantics end-to-end: buffer length num_sweeps,
        constant within each num_sweeps_per_beta block, and the levels are
        20 distinct, strictly increasing betas (a collapsed-constant schedule
        would fail the uniqueness assertions).
        """
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=5, num_sweeps=200, num_sweeps_per_beta=10, beta_range=(0.05, 5.0), seed=7)
        captured = self._capture_kernel_args(solver)
        solver.solve(model)

        betas = np.asarray(captured["args"][4])
        assert betas.shape == (200,)
        levels = betas.reshape(20, 10)
        for level in levels:
            assert np.all(level == level[0])
        assert np.unique(levels[:, 0]).size == 20
        assert np.all(np.diff(levels[:, 0]) > 0)

    def test_default_schedule_bit_identical_mocked(self, mock_cupy_env) -> None:
        """num_sweeps_per_beta=1 + linear reproduces the retired kernel ramp bit-for-bit."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=5, num_sweeps=200, beta_range=(0.05, 5.0), seed=7)
        captured = self._capture_kernel_args(solver)
        solver.solve(model)

        betas = np.asarray(captured["args"][4])
        expected = 0.05 + (5.0 - 0.05) * (np.arange(200, dtype=np.float64) / np.float64(199))
        np.testing.assert_array_equal(betas, expected)

    def test_single_beta_level_uses_beta_end_mocked(self, mock_cupy_env) -> None:
        """num_sweeps_per_beta == num_sweeps runs a cold quench at beta_end.

        Matches SolverCPU and SolverGPU Metal engine (QUI-685); the retired
        in-kernel ramp used beta_start for this degenerate case.
        """
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=5, num_sweeps=50, num_sweeps_per_beta=50, beta_range=(0.05, 5.0), seed=7)
        captured = self._capture_kernel_args(solver)
        result = solver.solve(model)

        betas = np.asarray(captured["args"][4])
        assert betas.shape == (50,)
        assert np.all(betas == np.float64(5.0))
        assert result.metadata["params"]["num_betas"] == 1

    def test_geometric_schedule_mocked(self, mock_cupy_env) -> None:
        """The geometric schedule solves a trivial model and is recorded (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, beta_schedule_type="geometric", seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["beta_schedule_type"] == "geometric"

    def test_geometric_schedule_shape_mocked(self, mock_cupy_env) -> None:
        """The geometric schedule has a constant level ratio and spans beta_range."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(
            num_reads=5,
            num_sweeps=200,
            num_sweeps_per_beta=10,
            beta_range=(0.05, 5.0),
            beta_schedule_type="geometric",
            seed=7,
        )
        captured = self._capture_kernel_args(solver)
        solver.solve(model)

        betas = np.asarray(captured["args"][4])
        levels = betas.reshape(20, 10)[:, 0]
        ratios = np.diff(np.log(levels))
        assert np.allclose(ratios, ratios[0])
        assert levels[0] == pytest.approx(0.05)
        assert levels[-1] == pytest.approx(5.0)

    def test_num_sweeps_per_beta_spin_run_mocked(self, mock_cupy_env) -> None:
        """num_sweeps_per_beta > 1 solves a spin model through the spin kernel (mocked)."""
        _Solver = _cuda

        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _Solver(num_reads=10, num_sweeps=100, num_sweeps_per_beta=10, seed=42)
        result = solver.solve(model)

        assert result.energy == -2
        assert result.metadata["params"]["num_betas"] == 10

    def test_num_sweeps_per_beta_kwargs_override_mocked(self, mock_cupy_env) -> None:
        """Per-call kwargs override non-default constructor values (mocked)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, num_sweeps_per_beta=10, seed=1)
        result = solver.solve(model, num_sweeps_per_beta=5, beta_schedule_type="geometric")

        assert result.metadata["params"]["num_sweeps_per_beta"] == 5
        assert result.metadata["params"]["num_betas"] == 20
        assert result.metadata["params"]["beta_schedule_type"] == "geometric"

    def test_same_seed_reproducible_mocked(self, mock_cupy_env) -> None:
        """Identical seeds give identical best energy and sample (QUI-705)."""
        _Solver = _cuda

        model = XqmxModel.spin(6)
        model.set_quad(0, 1, 1)
        model.set_quad(1, 2, -1)
        model.set_quad(2, 3, 1)
        model.set_quad(3, 4, -1)
        model.set_quad(4, 5, 1)
        model.set_quad(0, 5, 1)

        r1 = _Solver(num_reads=4, num_sweeps=30, seed=7).solve(model)
        r2 = _Solver(num_reads=4, num_sweeps=30, seed=7).solve(model)

        assert r1.energy == r2.energy
        assert [r1.sample.get_linear(i) for i in range(6)] == [r2.sample.get_linear(i) for i in range(6)]

    def test_seed_none_solves_mocked(self, mock_cupy_env) -> None:
        """seed=None draws a random base seed and still solves (QUI-705)."""
        _Solver = _cuda

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        result = _Solver(num_reads=10, num_sweeps=100, seed=None).solve(model)

        assert result.energy == 0
        assert result.metadata["seed"] is None


# ---------------------------------------------------------------------------
# SolverGPU (CUDA engine) -- real GPU tests (requires cupy + NVIDIA GPU)
# ---------------------------------------------------------------------------


class TestSolverGPUCudaPlumbing:
    """SolverGPU(engine="cuda") settings reach the sampler (cupy and kernels faked)."""

    def test_settings_reach_the_sampler(self, monkeypatch) -> None:
        """Constructor values, per-call overrides and selectors flow through run()."""
        from xqsa.inprocess.cuda import InProcessCuda

        fake_cupy = types.ModuleType("cupy")
        fake_cupy.cuda = types.SimpleNamespace(runtime=types.SimpleNamespace(getDeviceCount=lambda: 1))
        monkeypatch.setitem(sys.modules, "cupy", fake_cupy)
        monkeypatch.setattr(InProcessCuda, "_to_dense_arrays", lambda self, model: (None, None))
        run_sa = MagicMock(return_value=({0: 1, 1: 0}, -1.0))
        monkeypatch.setattr(InProcessCuda, "_run_sa", run_sa)

        solver = SolverGPU(engine="cuda", num_sweeps=40, seed=3)
        result = solver.solve(XqmxModel.binary(2), num_reads=7, num_sweeps_per_beta=4)

        sa = run_sa.call_args.kwargs
        assert (sa["num_reads"], sa["num_sweeps"], sa["num_sweeps_per_beta"], sa["num_betas"]) == (7, 40, 4, 10)
        assert (sa["beta_schedule_type"], sa["beta_range"], sa["seed"]) == ("linear", None, 3)
        assert result.metadata["seed"] == 3
        assert result.metadata["reads"] == 7
        params = result.metadata["params"]
        assert (params["engine"], params["algorithm"], params["num_sweeps"]) == ("cuda", "sa", 40)
        assert params["raw_energy"] == -1.0


_has_cupy = True
try:
    import cupy  # noqa: F401
except ImportError:
    _has_cupy = False


@pytest.mark.cuda
@pytest.mark.skipif(
    not _IN_CI and not _has_cupy,
    reason="cupy not installed (skipped locally; runs and hard-fails in CI)",
)
class TestSolverGPUCuda:
    """Tests for the CUDA GPU simulated annealing solver (real hardware)."""

    def test_default_params(self) -> None:
        """SolverGPU (CUDA engine) stores default parameters."""
        solver = _cuda()
        assert solver._impl.algorithm == "sa"
        assert solver._impl.defaults["num_reads"] == 100
        assert solver._impl.defaults["num_sweeps"] == 1000
        assert solver._impl.defaults["beta_range"] is None
        assert solver._impl.defaults["seed"] is None
        assert solver._impl.defaults["num_sweeps_per_beta"] == 1
        assert solver._impl.defaults["beta_schedule_type"] == "linear"

    def test_auto_picks_cuda(self) -> None:
        """engine="auto" finds this host's GPU and records the engine that ran."""
        result = SolverGPU(engine="auto", num_reads=10, num_sweeps=100, seed=1).solve(XqmxModel.binary(2))
        assert result.metadata["params"]["engine"] == "cuda"

    def test_custom_params(self) -> None:
        """SolverGPU (CUDA engine) accepts custom parameters."""
        solver = _cuda(algorithm="sa", num_reads=50, num_sweeps=500, num_sweeps_per_beta=5, seed=42)
        assert solver._impl.defaults["num_reads"] == 50
        assert solver._impl.defaults["num_sweeps"] == 500
        assert solver._impl.defaults["num_sweeps_per_beta"] == 5
        assert solver._impl.defaults["seed"] == 42

    def test_solve_trivial_binary(self) -> None:
        """Solve a trivial 2-variable QUBO: minimize x0 + x1."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.sample, XqmxSample)
        assert isinstance(result.sample, XqmxSample)
        assert result.sample.size == 2
        assert result.energy == 0
        assert isinstance(result.energy, int)
        assert result.timing > 0.0
        assert result.metadata["reads"] == 10
        assert result.metadata["seed"] == 42
        assert result.metadata["params"]["algorithm"] == "sa"
        assert result.metadata["params"]["engine"] == "cuda"

    def test_solve_trivial_spin(self) -> None:
        """Solve a trivial Ising model: minimize -s0 - s1."""
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.energy, int)
        assert result.energy == -2
        assert result.sample.size == 2
        for i in range(2):
            assert result.sample.get_linear(i) in (-1, 1)

    def test_solve_antiferromagnetic(self) -> None:
        """Solve x0*x1 with positive coupling: optimal is x0 != x1."""
        model = XqmxModel.binary(2)
        model.set_quad(0, 1, 1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        x0 = result.sample.get_linear(0)
        x1 = result.sample.get_linear(1)
        assert x0 * x1 == 0

    def test_solve_preserves_grid(self) -> None:
        """Solver preserves rows/cols from the model."""
        model = XqmxModel.binary(4, rows=2, cols=2)
        model.set_linear(0, 1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert result.sample.rows == 2
        assert result.sample.cols == 2

    def test_solve_rejects_sample_mode(self) -> None:
        """Solve rejects a sample passed as a model."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        solver = _cuda()
        with pytest.raises(ValueError, match="XqmxModel"):
            solver.solve(sample)

    def test_kwargs_override(self) -> None:
        """Per-call kwargs override constructor defaults."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _cuda(num_reads=100, seed=1)
        result = solver.solve(model, num_reads=5, seed=99)

        assert result.metadata["reads"] == 5
        assert result.metadata["seed"] == 99
        assert result.metadata["params"]["num_sweeps"] == 1000

    def test_energy_matches_model_energy(self) -> None:
        """Solver-reported energy matches model.energy."""
        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, -3)
        model.set_quad(0, 1, 5)

        solver = _cuda(num_reads=50, num_sweeps=500, seed=42)
        result = solver.solve(model)

        expected_energy = model.energy(result.sample)
        assert result.energy == expected_energy
        assert isinstance(result.energy, int)

    def test_num_reads_validation(self) -> None:
        """num_reads < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _cuda()
        with pytest.raises(ValueError, match="num_reads"):
            solver.solve(model, num_reads=0)

    def test_num_sweeps_validation(self) -> None:
        """num_sweeps < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _cuda()
        with pytest.raises(ValueError, match="num_sweeps"):
            solver.solve(model, num_sweeps=0)

    def test_algorithm_validation_init(self) -> None:
        """Unsupported algorithm in __init__ raises ValueError."""
        with pytest.raises(ValueError, match="not available in-process"):
            _cuda(algorithm="gibbs")

    def test_algorithm_per_call_rejected(self) -> None:
        """A per-call algorithm keyword raises TypeError: it is constructor-only."""
        model = XqmxModel.binary(2)
        solver = _cuda()
        with pytest.raises(TypeError, match="algorithm"):
            solver.solve(model, algorithm="gibbs")

    def test_beta_range_passthrough(self) -> None:
        """beta_range is recorded in result metadata."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model, beta_range=(0.1, 5.0))

        assert result.metadata["params"]["beta_range"] == (0.1, 5.0)

    def test_metadata_schema(self) -> None:
        """Metadata has exactly {seed, reads, params} top-level keys."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _cuda(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert set(result.metadata.keys()) == {"seed", "reads", "params"}
        assert set(result.metadata["params"].keys()) == {
            "algorithm",
            "engine",
            "num_sweeps",
            "num_sweeps_per_beta",
            "num_betas",
            "beta_range",
            "beta_schedule_type",
            "raw_energy",
        }

    def test_num_sweeps_per_beta_validation(self) -> None:
        """num_sweeps_per_beta < 1 raises, and indivisible counts raise."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _cuda()
        with pytest.raises(ValueError, match="num_sweeps_per_beta"):
            solver.solve(model, num_sweeps_per_beta=0)
        with pytest.raises(ValueError, match="divisible"):
            solver.solve(model, num_sweeps=200, num_sweeps_per_beta=7)

    def test_num_sweeps_per_beta_run(self) -> None:
        """num_sweeps_per_beta > 1 solves and records the schedule split."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _cuda(num_reads=20, num_sweeps=200, num_sweeps_per_beta=10, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["num_sweeps"] == 200
        assert result.metadata["params"]["num_sweeps_per_beta"] == 10
        assert result.metadata["params"]["num_betas"] == 20

    def test_geometric_schedule(self) -> None:
        """The geometric beta schedule solves a trivial model on real hardware."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _cuda(num_reads=20, num_sweeps=200, beta_schedule_type="geometric", seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["beta_schedule_type"] == "geometric"

    def test_reduction_consistency_integer_n512(self) -> None:
        """Kernel-accumulated energy matches the exact host energy at n=512.

        n > _THREADS_PER_REPLICA exercises multi-element strides plus the full
        block-wide reduction on real hardware: the bit-identical trajectory
        gate ran at n in {64, 256}, where the strided loop gives each thread
        at most one term, so the intra-thread multi-term accumulation was
        never verified integer-exact. Integer coefficients keep every float64
        sum exact, so any reduction race, mis-partition, or missing barrier
        surfaces as a mismatch between the incrementally accumulated kernel
        energy and the host recompute.
        """
        rng = np.random.default_rng(0)
        n = 512
        model = XqmxModel.binary(n)
        for i in range(n):
            for j in range(i + 1, n):
                if rng.random() < 0.25:
                    model.set_quad(i, j, 1)

        solver = _cuda(algorithm="sa", num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert float(result.metadata["params"]["raw_energy"]) == float(result.energy)


# ---------------------------------------------------------------------------
# SolverGPU (Metal engine) -- mocked tests (no Apple GPU required, runs everywhere)
# ---------------------------------------------------------------------------


def _cpu_sa(h, j_matrix, beta, samples, energies, n, num_sweeps, is_spin, base_seed):
    """Reference CPU simulated annealing matching the Metal SA kernel ABI."""
    rng = np.random.default_rng(base_seed)
    for rid in range(samples.shape[0]):
        x = samples[rid]
        energy = 0.0
        for i in range(n):
            xi = float(x[i])
            energy += h[i] * xi
            for j in range(i + 1, n):
                energy += j_matrix[i, j] * xi * float(x[j])

        for sweep in range(num_sweeps):
            b = float(beta[sweep])
            for i in range(n):
                local = h[i]
                for j in range(n):
                    if j == i:
                        continue
                    local += j_matrix[i, j] * float(x[j])
                delta_e = (-2.0 * float(x[i]) * local) if is_spin else (local * float(1 - 2 * x[i]))
                r = rng.random()
                if delta_e <= 0.0 or r < np.exp(-delta_e * b):
                    x[i] = -x[i] if is_spin else 1 - x[i]
                    energy += delta_e
        energies[rid] = energy


def _cpu_gibbs(
    h, j_matrix, beta, samples, energies, starts, counts, nodes, n, num_sweeps, num_colors, is_spin, base_seed
):
    """Reference CPU block Gibbs sampler matching the Metal Gibbs kernel ABI."""
    rng = np.random.default_rng(base_seed)
    for rid in range(samples.shape[0]):
        x = samples[rid]
        for sweep in range(num_sweeps):
            b = float(beta[sweep])
            for c in range(num_colors):
                start = int(starts[c])
                count = int(counts[c])
                for k in range(count):
                    i = int(nodes[start + k])
                    h_eff = h[i]
                    for j in range(n):
                        if j == i:
                            continue
                        h_eff += j_matrix[i, j] * float(x[j])
                    r = rng.random()
                    if is_spin:
                        p_plus = 1.0 / (1.0 + np.exp(2.0 * b * h_eff))
                        x[i] = 1 if r < p_plus else -1
                    else:
                        p_one = 1.0 / (1.0 + np.exp(b * h_eff))
                        x[i] = 1 if r < p_one else 0

        energy = 0.0
        for i in range(n):
            xi = float(x[i])
            energy += h[i] * xi
            for j in range(i + 1, n):
                energy += j_matrix[i, j] * xi * float(x[j])
        energies[rid] = energy


@pytest.fixture
def mock_metal_env(monkeypatch):
    """Inject a fake ``Metal`` module backed by numpy CPU references.

    The fake reproduces the slice of the pyobjc-Metal API that
    ``SolverGPU(engine="metal")`` drives (device, library, function, pipeline, queue,
    command buffer, encoder, buffers). ``waitUntilCompleted`` decodes the
    buffers the solver bound -- by the documented kernel ABI -- and runs the
    corresponding CPU SA/Gibbs reference, writing results back into the
    shared sample and energy buffers.

    This validates the host orchestration and buffer ABI (which buffer and
    scalar lands at which index), schedule/colouring construction, and energy
    bookkeeping. It does NOT validate the MSL kernels themselves: the kernel
    source is never compiled, and the CPU reference uses numpy's RNG rather
    than the on-device xorshift32, so acceptance/sampling decisions differ
    from real hardware. Kernel correctness is covered by ``TestSolverGPUMetal``
    (real Apple GPU), which is skipped without hardware.
    """
    import types as _types

    def _i32(raw):
        return int(np.frombuffer(raw, dtype=np.int32, count=1)[0])

    def _u32(raw):
        return int(np.frombuffer(raw, dtype=np.uint32, count=1)[0])

    class _Contents:
        def __init__(self, raw):
            self._raw = raw

        def as_buffer(self, length):
            return memoryview(self._raw)[:length]

    class _Buffer:
        def __init__(self, raw):
            self._raw = bytearray(raw)

        def contents(self):
            return _Contents(self._raw)

        def length(self):
            return len(self._raw)

    class _Function:
        def __init__(self, name):
            self._name = name

    class _Library:
        def newFunctionWithName_(self, name):
            return _Function(name)

    class _Pipeline:
        def __init__(self, name):
            self._name = name

        def maxTotalThreadsPerThreadgroup(self):
            return 1024

    class _Encoder:
        def __init__(self):
            self.buffers = {}
            self.scalars = {}
            self.function = None
            self.num_reads = 0

        def setComputePipelineState_(self, pipeline):
            self.function = pipeline._name

        def setBuffer_offset_atIndex_(self, buf, offset, index):
            self.buffers[index] = buf

        def setBytes_length_atIndex_(self, data, length, index):
            self.scalars[index] = bytes(data)

        def dispatchThreadgroups_threadsPerThreadgroup_(self, grid, per_group):
            self.num_reads = int(grid[0])
            self.threads_per_group = tuple(int(v) for v in per_group)

        def endEncoding(self):
            pass

        def run(self):
            if self.function == "sa_metal":
                self._run_sa()
            elif self.function == "gibbs_metal":
                self._run_gibbs()
            else:
                raise AssertionError(f"unexpected kernel {self.function!r}")

        def _decode_common(self, n_index):
            n = _i32(self.scalars[n_index])
            num_reads = self.num_reads
            h = np.frombuffer(self.buffers[0]._raw, dtype=np.float32, count=n)
            j_matrix = np.frombuffer(self.buffers[1]._raw, dtype=np.float32, count=n * n).reshape(n, n)
            beta = np.frombuffer(self.buffers[2]._raw, dtype=np.float32)
            samples = np.frombuffer(self.buffers[3]._raw, dtype=np.int32).reshape(num_reads, n)
            energies = np.frombuffer(self.buffers[4]._raw, dtype=np.float32)
            return n, num_reads, h, j_matrix, beta, samples, energies

        def _run_sa(self):
            n, _num_reads, h, j_matrix, beta, samples, energies = self._decode_common(5)
            num_sweeps = _i32(self.scalars[6])
            base_seed = _u32(self.scalars[7])
            is_spin = bool(_i32(self.scalars[8]))
            _cpu_sa(h, j_matrix, beta, samples, energies, n, num_sweeps, is_spin, base_seed)

        def _run_gibbs(self):
            n, _num_reads, h, j_matrix, beta, samples, energies = self._decode_common(8)
            num_sweeps = _i32(self.scalars[9])
            base_seed = _u32(self.scalars[10])
            num_colors = _i32(self.scalars[11])
            is_spin = bool(_i32(self.scalars[12]))
            starts = np.frombuffer(self.buffers[5]._raw, dtype=np.int32)
            counts = np.frombuffer(self.buffers[6]._raw, dtype=np.int32)
            nodes = np.frombuffer(self.buffers[7]._raw, dtype=np.int32)
            _cpu_gibbs(
                h,
                j_matrix,
                beta,
                samples,
                energies,
                starts,
                counts,
                nodes,
                n,
                num_sweeps,
                num_colors,
                is_spin,
                base_seed,
            )

    class _CommandBuffer:
        def __init__(self):
            self._encoder = None

        def computeCommandEncoder(self):
            self._encoder = _Encoder()
            return self._encoder

        def commit(self):
            pass

        def waitUntilCompleted(self):
            self._encoder.run()

        def status(self):
            return 4  # MTLCommandBufferStatusCompleted

        def error(self):
            return None

    class _Queue:
        def commandBuffer(self):
            return _CommandBuffer()

    class _Device:
        def name(self):
            return "MockMetal"

        def newLibraryWithSource_options_error_(self, source, options, error):
            return (_Library(), None)

        def newComputePipelineStateWithFunction_error_(self, function, error):
            return (_Pipeline(function._name), None)

        def newCommandQueue(self):
            return _Queue()

        def newBufferWithBytes_length_options_(self, data, length, options):
            return _Buffer(data)

        def newBufferWithLength_options_(self, length, options):
            return _Buffer(bytearray(length))

    fake_metal = _types.ModuleType("Metal")
    fake_metal.MTLResourceStorageModeShared = 0
    fake_metal.MTLCommandBufferStatusError = 5
    fake_metal.MTLCreateSystemDefaultDevice = lambda: _Device()
    fake_metal.MTLSizeMake = lambda a, b, c: (a, b, c)

    monkeypatch.setitem(sys.modules, "Metal", fake_metal)
    return fake_metal


class TestSolverGPUMetalMocked:
    """Tests for SolverGPU (Metal engine) with a mocked Metal framework (no GPU)."""

    def test_solve_trivial_binary_sa_mocked(self, mock_metal_env) -> None:
        """Solve a trivial QUBO with the SA algorithm through the mock."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(algorithm="sa", num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert result.energy == 0
        assert result.energy == model.energy(result.sample)

    def test_solve_trivial_spin_sa_mocked(self, mock_metal_env) -> None:
        """Solve a trivial Ising with the SA algorithm through the mock."""
        _Solver = _metal

        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _Solver(algorithm="sa", num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert result.energy == -2
        assert result.energy == model.energy(result.sample)

    def test_solve_trivial_binary_gibbs_mocked(self, mock_metal_env) -> None:
        """Solve a trivial QUBO with the Gibbs algorithm through the mock."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(algorithm="gibbs", num_reads=50, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.energy == model.energy(result.sample)

    def test_solve_trivial_spin_gibbs_mocked(self, mock_metal_env) -> None:
        """Solve a trivial Ising with the Gibbs algorithm through the mock."""
        _Solver = _metal

        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _Solver(algorithm="gibbs", num_reads=50, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.energy == -2
        assert result.energy == model.energy(result.sample)

    def test_solve_antiferromagnetic_gibbs_mocked(self, mock_metal_env) -> None:
        """Gibbs on coupled vars exercises graph colouring (two colours)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_quad(0, 1, 1)

        solver = _Solver(algorithm="gibbs", num_reads=50, num_sweeps=200, seed=42)
        result = solver.solve(model)

        x0 = result.sample.get_linear(0)
        x1 = result.sample.get_linear(1)
        assert x0 * x1 == 0
        assert result.energy == model.energy(result.sample)

    def test_energy_matches_model_energy_mocked(self, mock_metal_env) -> None:
        """Solver-reported energy matches model.energy (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, -3)
        model.set_quad(0, 1, 5)

        solver = _Solver(num_reads=50, num_sweeps=300, seed=42)
        result = solver.solve(model)

        assert result.energy == model.energy(result.sample)
        assert isinstance(result.energy, int)

    def test_kwargs_override_mocked(self, mock_metal_env) -> None:
        """Per-call kwargs override constructor defaults (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=100, seed=1)
        result = solver.solve(model, num_reads=5, seed=99)

        assert result.metadata["reads"] == 5
        assert result.metadata["seed"] == 99
        assert result.metadata["params"]["num_sweeps"] == 1000

    def test_metadata_schema_mocked(self, mock_metal_env) -> None:
        """Metadata has exactly {seed, reads, params} keys (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert set(result.metadata.keys()) == {"seed", "reads", "params"}
        assert set(result.metadata["params"].keys()) == {
            "algorithm",
            "engine",
            "num_sweeps",
            "num_sweeps_per_beta",
            "num_betas",
            "beta_range",
            "beta_schedule_type",
            "raw_energy",
        }

    def test_algorithm_validation_mocked(self, mock_metal_env) -> None:
        """Unsupported algorithm raises ValueError (mocked)."""
        _Solver = _metal

        with pytest.raises(ValueError, match="not available in-process"):
            _Solver(algorithm="metropolis")

    def test_schedule_validation_mocked(self, mock_metal_env) -> None:
        """Unsupported beta_schedule_type raises ValueError (mocked)."""
        _Solver = _metal

        with pytest.raises(ValueError, match="beta_schedule_type"):
            _Solver(beta_schedule_type="exponential")

    def test_algorithm_per_call_rejected_mocked(self, mock_metal_env) -> None:
        """A per-call algorithm keyword raises TypeError: it is constructor-only (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        solver = _Solver()
        with pytest.raises(TypeError, match="algorithm"):
            solver.solve(model, algorithm="metropolis")

    def test_beta_range_passthrough_mocked(self, mock_metal_env) -> None:
        """beta_range is recorded in result metadata (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model, beta_range=(0.1, 5.0))

        assert result.metadata["params"]["beta_range"] == (0.1, 5.0)

    def test_missing_metal_raises(self, monkeypatch) -> None:
        """ImportError with install hint when Metal is not installed."""
        monkeypatch.setitem(sys.modules, "Metal", None)
        with pytest.raises(ImportError, match="pip install xquad"):
            _Solver = _metal

            _Solver()

    def test_no_gpu_raises(self, mock_metal_env) -> None:
        """RuntimeError when no Metal device is present."""
        mock_metal_env.MTLCreateSystemDefaultDevice = lambda: None
        with pytest.raises(RuntimeError, match="No Metal GPU"):
            _Solver = _metal

            _Solver()

    def test_num_reads_validation_mocked(self, mock_metal_env) -> None:
        """num_reads < 1 raises ValueError (host-side, no GPU needed)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match="num_reads"):
            _Solver().solve(model, num_reads=0)

    def test_num_sweeps_validation_mocked(self, mock_metal_env) -> None:
        """num_sweeps < 1 raises ValueError (host-side, no GPU needed)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match="num_sweeps"):
            _Solver().solve(model, num_sweeps=0)

    def test_num_sweeps_per_beta_validation_mocked(self, mock_metal_env) -> None:
        """num_sweeps_per_beta < 1 raises, and indivisible counts raise (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        with pytest.raises(ValueError, match="num_sweeps_per_beta"):
            _Solver().solve(model, num_sweeps_per_beta=0)
        with pytest.raises(ValueError, match="divisible"):
            _Solver().solve(model, num_sweeps=200, num_sweeps_per_beta=7)
        with pytest.raises(ValueError, match="must be an int, got float"):
            _Solver().solve(model, num_sweeps_per_beta=2.5)

    def _capture_beta_buffer(self, solver, model):
        """Run ``solve`` and return the beta buffer bound to the Metal encoder."""
        captured: dict = {}
        original_queue = solver._impl._device.newCommandQueue

        def capturing_queue():
            queue = original_queue()
            original_buffer = queue.commandBuffer

            def capturing_buffer():
                command_buffer = original_buffer()
                original_encoder = command_buffer.computeCommandEncoder

                def capturing_encoder():
                    encoder = original_encoder()
                    captured["encoder"] = encoder
                    return encoder

                command_buffer.computeCommandEncoder = capturing_encoder
                return command_buffer

            queue.commandBuffer = capturing_buffer
            return queue

        solver._impl._device.newCommandQueue = capturing_queue
        result = solver.solve(model)
        beta = np.frombuffer(captured["encoder"].buffers[2]._raw, dtype=np.float32)
        return result, beta

    def test_num_sweeps_per_beta_run_mocked(self, mock_metal_env) -> None:
        """num_sweeps_per_beta > 1 expands the schedule and records the split (mocked).

        Verifies the divide semantics end-to-end: the beta buffer bound to the
        kernel (ABI index 2) is the per-sweep schedule of length ``num_sweeps``,
        holding each of the ``num_betas`` levels for ``num_sweeps_per_beta``
        consecutive sweeps.
        """
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(algorithm="sa", num_reads=10, num_sweeps=200, num_sweeps_per_beta=10, seed=42)
        result, beta = self._capture_beta_buffer(solver, model)

        assert result.energy == 0
        assert result.metadata["params"]["num_sweeps"] == 200
        assert result.metadata["params"]["num_sweeps_per_beta"] == 10
        assert result.metadata["params"]["num_betas"] == 20

        assert beta.shape == (200,)
        # Each temperature level is held for num_sweeps_per_beta consecutive sweeps.
        levels = beta.reshape(20, 10)
        for level in levels:
            assert np.all(level == level[0])
        assert np.unique(levels[:, 0]).size == 20
        assert np.all(np.diff(levels[:, 0]) > 0)

    def test_default_beta_schedule_is_bit_identical_mocked(self, mock_metal_env) -> None:
        """The default one-beta-per-sweep buffer matches the legacy schedule."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)
        solver = _Solver(algorithm="sa", num_reads=10, num_sweeps=200, seed=42)
        result, beta = self._capture_beta_buffer(solver, model)

        expected = solver._impl._compute_beta_schedule(
            200, result.metadata["params"]["beta_range"], result.metadata["params"]["beta_schedule_type"]
        )
        np.testing.assert_array_equal(beta, expected)

    def test_single_temperature_level_uses_beta_end_mocked(self, mock_metal_env) -> None:
        """A single temperature level binds beta_end for every sweep."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)
        solver = _Solver(algorithm="sa", num_reads=10, num_sweeps=50, num_sweeps_per_beta=50, seed=42)
        result, beta = self._capture_beta_buffer(solver, model)

        beta_end = result.metadata["params"]["beta_range"][-1]
        assert result.metadata["params"]["num_betas"] == 1
        np.testing.assert_array_equal(beta, np.full(50, beta_end, dtype=np.float32))

    def test_linear_schedule_mocked(self, mock_metal_env) -> None:
        """The linear beta schedule solves a trivial model (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(num_reads=20, num_sweeps=200, beta_schedule_type="linear", seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["beta_schedule_type"] == "linear"

    def test_single_sweep_mocked(self, mock_metal_env) -> None:
        """num_sweeps == 1 exercises the schedule special case (mocked)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _Solver(num_reads=50, num_sweeps=1, seed=42)
        result = solver.solve(model)

        assert result.energy == model.energy(result.sample)

    def test_single_sweep_uses_beta_end(self, mock_metal_env) -> None:
        """num_sweeps == 1 anneals at beta_end, matching dwave-samplers."""
        _Solver = _metal

        solver = _Solver()
        beta_start, beta_end = 0.05, 5.0
        for schedule_type in ("geometric", "linear"):
            schedule = solver._impl._compute_beta_schedule(1, (beta_start, beta_end), schedule_type)
            assert schedule.shape == (1,)
            assert schedule[0] == pytest.approx(beta_end)

    def test_compute_beta_schedule_length_mocked(self, mock_metal_env) -> None:
        """_compute_beta_schedule returns one beta per temperature level."""
        _Solver = _metal

        solver = _Solver()
        for schedule_type in ("geometric", "linear"):
            schedule = solver._impl._compute_beta_schedule(20, (0.05, 5.0), schedule_type)
            assert schedule.shape == (20,)

    def test_command_buffer_error_raises_mocked(self, mock_metal_env) -> None:
        """A GPU command-buffer error surfaces as RuntimeError, not silently."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(num_reads=5, num_sweeps=10, seed=42)
        # Patch the device's queue so dispatched command buffers report failure.
        original_queue = solver._impl._device.newCommandQueue

        def failing_queue():
            queue = original_queue()
            original_buffer = queue.commandBuffer

            def failing_buffer():
                cb = original_buffer()
                cb.status = lambda: mock_metal_env.MTLCommandBufferStatusError
                cb.error = lambda: "simulated GPU failure"
                return cb

            queue.commandBuffer = failing_buffer
            return queue

        solver._impl._device.newCommandQueue = failing_queue
        with pytest.raises(RuntimeError, match="command buffer failed"):
            solver.solve(model)

    def test_graph_coloring_is_valid_mocked(self, mock_metal_env) -> None:
        """Greedy colouring partitions all nodes and gives no edge one colour."""
        _Solver = _metal

        # Triangle + a pendant: forces >= 3 colours and a non-trivial layout.
        model = XqmxModel.binary(4)
        for i, j in [(0, 1), (1, 2), (0, 2), (2, 3)]:
            model.set_quad(i, j, 1)

        solver = _Solver()
        starts, counts, nodes, num_colors = solver._impl._compute_graph_coloring(model)

        # Every node appears exactly once across the colour slices.
        seen = sorted(int(nodes[starts[c] + k]) for c in range(num_colors) for k in range(int(counts[c])))
        assert seen == list(range(model.size))

        # color[node] lookup; no edge may join two same-colour nodes.
        color_of = {int(nodes[starts[c] + k]): c for c in range(num_colors) for k in range(int(counts[c]))}
        for (i, j), _ in model.quadratic_items():
            assert color_of[i] != color_of[j]

    def test_sa_dispatch_width_mocked(self, mock_metal_env) -> None:
        """The sa pipeline dispatches _SA_THREADGROUP_WIDTH threads per replica (QUI-852)."""
        from xqsa.inprocess.metal import _SA_THREADGROUP_WIDTH

        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(algorithm="sa", num_reads=5, num_sweeps=10, seed=1)
        captured: dict = {}
        original_queue = solver._impl._device.newCommandQueue

        def capturing_queue():
            queue = original_queue()
            original_buffer = queue.commandBuffer

            def capturing_buffer():
                cb = original_buffer()
                original_encoder = cb.computeCommandEncoder

                def capturing_encoder():
                    encoder = original_encoder()
                    captured["encoder"] = encoder
                    return encoder

                cb.computeCommandEncoder = capturing_encoder
                return cb

            queue.commandBuffer = capturing_buffer
            return queue

        solver._impl._device.newCommandQueue = capturing_queue
        solver.solve(model)

        assert _SA_THREADGROUP_WIDTH == 256
        # Mock pipeline reports maxTotalThreadsPerThreadgroup == 1024, so the
        # clamp resolves to the full width.
        assert captured["encoder"].threads_per_group == (256, 1, 1)

    def test_gibbs_dispatch_width_mocked(self, mock_metal_env) -> None:
        """The gibbs pipeline keeps one thread per replica (out of QUI-852 scope)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(algorithm="gibbs", num_reads=5, num_sweeps=10, seed=1)
        captured: dict = {}
        original_queue = solver._impl._device.newCommandQueue

        def capturing_queue():
            queue = original_queue()
            original_buffer = queue.commandBuffer

            def capturing_buffer():
                cb = original_buffer()
                original_encoder = cb.computeCommandEncoder

                def capturing_encoder():
                    encoder = original_encoder()
                    captured["encoder"] = encoder
                    return encoder

                cb.computeCommandEncoder = capturing_encoder
                return cb

            queue.commandBuffer = capturing_buffer
            return queue

        solver._impl._device.newCommandQueue = capturing_queue
        solver.solve(model)

        assert captured["encoder"].threads_per_group == (1, 1, 1)

    def test_sa_dispatch_width_down_clamps_mocked(self, mock_metal_env) -> None:
        """The sa dispatch clamps to the largest power of two <= the pipeline max (QUI-852)."""
        _Solver = _metal

        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _Solver(algorithm="sa", num_reads=5, num_sweeps=10, seed=1)
        # Force the cached_property to compile and cache the sa pipeline now, so
        # patching its class below is visible to the (already-cached) instance
        # that solve() will use.
        type(solver._impl._sa_pipeline).maxTotalThreadsPerThreadgroup = lambda self: 96

        captured: dict = {}
        original_queue = solver._impl._device.newCommandQueue

        def capturing_queue():
            queue = original_queue()
            original_buffer = queue.commandBuffer

            def capturing_buffer():
                cb = original_buffer()
                original_encoder = cb.computeCommandEncoder

                def capturing_encoder():
                    encoder = original_encoder()
                    captured["encoder"] = encoder
                    return encoder

                cb.computeCommandEncoder = capturing_encoder
                return cb

            queue.commandBuffer = capturing_buffer
            return queue

        solver._impl._device.newCommandQueue = capturing_queue
        solver.solve(model)

        # 96 is not a power of two; the largest power of two <= 96 is 64.
        assert captured["encoder"].threads_per_group == (64, 1, 1)


# ---------------------------------------------------------------------------
# SolverGPU (Metal engine) -- real GPU tests (requires macOS + Metal)
# ---------------------------------------------------------------------------


_has_metal = True
try:
    import Metal as _real_metal  # noqa: F401

    _has_metal = _real_metal.MTLCreateSystemDefaultDevice() is not None
except ImportError:
    _has_metal = False


@pytest.mark.metal
@pytest.mark.skipif(
    not _IN_CI and not _has_metal,
    reason="Metal GPU not available (skipped locally; runs and hard-fails in CI)",
)
class TestSolverGPUMetal:
    """Tests for the Metal GPU solver (real Apple hardware)."""

    def test_default_params(self) -> None:
        """SolverGPU (Metal engine) stores default parameters."""
        solver = _metal()
        assert solver._impl.algorithm == "sa"
        assert solver._impl.defaults["num_reads"] == 100
        assert solver._impl.defaults["num_sweeps"] == 1000
        assert solver._impl.defaults["num_sweeps_per_beta"] == 1
        assert solver._impl.defaults["beta_range"] is None
        assert solver._impl.defaults["beta_schedule_type"] == "geometric"
        assert solver._impl.defaults["seed"] is None

    def test_auto_picks_metal(self) -> None:
        """engine="auto" finds this host's GPU and records the engine that ran."""
        result = SolverGPU(engine="auto", num_reads=10, num_sweeps=100, seed=1).solve(XqmxModel.binary(2))
        assert result.metadata["params"]["engine"] == "metal"

    def test_custom_params(self) -> None:
        """SolverGPU (Metal engine) accepts custom parameters."""
        solver = _metal(algorithm="gibbs", num_reads=50, num_sweeps=500, num_sweeps_per_beta=5, seed=42)
        assert solver._impl.algorithm == "gibbs"
        assert solver._impl.defaults["num_reads"] == 50
        assert solver._impl.defaults["num_sweeps"] == 500
        assert solver._impl.defaults["num_sweeps_per_beta"] == 5
        assert solver._impl.defaults["seed"] == 42

    def test_solve_trivial_binary_sa(self) -> None:
        """Solve a trivial 2-variable QUBO with SA: minimize x0 + x1."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _metal(algorithm="sa", num_reads=20, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert isinstance(result, SolverResult)
        assert isinstance(result.sample, XqmxSample)
        assert result.energy == 0
        assert isinstance(result.energy, int)
        assert result.timing > 0.0
        assert result.metadata["reads"] == 20
        assert result.metadata["params"]["algorithm"] == "sa"
        assert result.metadata["params"]["engine"] == "metal"

    def test_solve_trivial_spin_sa(self) -> None:
        """Solve a trivial Ising with SA: minimize -s0 - s1 (ground +1,+1)."""
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _metal(algorithm="sa", num_reads=20, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.energy == -2
        for i in range(2):
            assert result.sample.get_linear(i) in (-1, 1)

    def test_solve_trivial_binary_gibbs(self) -> None:
        """Solve a trivial QUBO with the Gibbs algorithm."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _metal(algorithm="gibbs", num_reads=50, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.energy == model.energy(result.sample)

    def test_solve_trivial_spin_gibbs(self) -> None:
        """Solve a trivial Ising with the Gibbs algorithm."""
        model = XqmxModel.spin(2)
        model.set_linear(0, -1)
        model.set_linear(1, -1)

        solver = _metal(algorithm="gibbs", num_reads=50, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.energy == -2
        assert result.energy == model.energy(result.sample)

    def test_solve_antiferromagnetic(self) -> None:
        """Solve x0*x1 with positive coupling: optimal is x0 != x1."""
        model = XqmxModel.binary(2)
        model.set_quad(0, 1, 1)

        solver = _metal(num_reads=20, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.sample.get_linear(0) * result.sample.get_linear(1) == 0

    def test_solve_preserves_grid(self) -> None:
        """Solver preserves rows/cols from the model."""
        model = XqmxModel.binary(4, rows=2, cols=2)
        model.set_linear(0, 1)

        solver = _metal(num_reads=20, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert result.sample.rows == 2
        assert result.sample.cols == 2

    def test_solve_rejects_sample_mode(self) -> None:
        """Solve rejects a sample passed as a model."""
        sample = XqmxSample.default(Domain.BINARY, 2)
        solver = _metal()
        with pytest.raises(ValueError, match="XqmxModel"):
            solver.solve(sample)

    def test_energy_matches_model_energy(self) -> None:
        """Solver-reported energy matches model.energy."""
        model = XqmxModel.binary(3)
        model.set_linear(0, -2)
        model.set_linear(1, -3)
        model.set_quad(0, 1, 5)

        solver = _metal(num_reads=50, num_sweeps=500, seed=42)
        result = solver.solve(model)

        assert result.energy == model.energy(result.sample)
        assert isinstance(result.energy, int)

    def test_num_reads_validation(self) -> None:
        """num_reads < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _metal()
        with pytest.raises(ValueError, match="num_reads"):
            solver.solve(model, num_reads=0)

    def test_num_sweeps_validation(self) -> None:
        """num_sweeps < 1 raises ValueError."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _metal()
        with pytest.raises(ValueError, match="num_sweeps"):
            solver.solve(model, num_sweeps=0)

    def test_algorithm_validation_init(self) -> None:
        """Unsupported algorithm in __init__ raises ValueError."""
        with pytest.raises(ValueError, match="not available in-process"):
            _metal(algorithm="metropolis")

    def test_num_sweeps_per_beta_validation(self) -> None:
        """num_sweeps_per_beta < 1 raises, and indivisible counts raise."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        solver = _metal()
        with pytest.raises(ValueError, match="num_sweeps_per_beta"):
            solver.solve(model, num_sweeps_per_beta=0)
        with pytest.raises(ValueError, match="divisible"):
            solver.solve(model, num_sweeps=200, num_sweeps_per_beta=7)
        with pytest.raises(ValueError, match="must be an int, got float"):
            solver.solve(model, num_sweeps_per_beta=2.5)

    def test_single_temperature_level_uses_beta_end(self) -> None:
        """A single Metal temperature level uses the coldest beta."""
        solver = _metal()
        beta_start, beta_end = 0.05, 5.0
        for schedule_type in ("geometric", "linear"):
            schedule = solver._impl._compute_beta_schedule(1, (beta_start, beta_end), schedule_type)
            assert schedule.shape == (1,)
            assert schedule[0] == pytest.approx(beta_end)

    def test_num_sweeps_per_beta_run(self) -> None:
        """num_sweeps_per_beta > 1 solves and records the schedule split."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _metal(algorithm="sa", num_reads=20, num_sweeps=200, num_sweeps_per_beta=10, seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["num_sweeps"] == 200
        assert result.metadata["params"]["num_sweeps_per_beta"] == 10
        assert result.metadata["params"]["num_betas"] == 20

    def test_linear_schedule(self) -> None:
        """The linear beta schedule also solves a trivial model."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)
        model.set_linear(1, 1)

        solver = _metal(num_reads=20, num_sweeps=200, beta_schedule_type="linear", seed=42)
        result = solver.solve(model)

        assert result.energy == 0
        assert result.metadata["params"]["beta_schedule_type"] == "linear"

    def test_metadata_schema(self) -> None:
        """Metadata has exactly {seed, reads, params} top-level keys."""
        model = XqmxModel.binary(2)
        model.set_linear(0, 1)

        solver = _metal(num_reads=20, num_sweeps=200, seed=42)
        result = solver.solve(model)

        assert set(result.metadata.keys()) == {"seed", "reads", "params"}
        assert set(result.metadata["params"].keys()) == {
            "algorithm",
            "engine",
            "num_sweeps",
            "num_sweeps_per_beta",
            "num_betas",
            "beta_range",
            "beta_schedule_type",
            "raw_energy",
        }

    def test_reduction_consistency_integer_n512(self) -> None:
        """Kernel-accumulated energy matches the exact host energy at n=512.

        n > _SA_THREADGROUP_WIDTH exercises multi-element strides plus the full
        threadgroup reduction on real hardware (the other metal tests use tiny
        n where most lanes are idle). Integer coefficients keep every float32
        sum exact below 2**24, so any reduction race, mis-partition, or missing
        barrier surfaces as a mismatch between the incrementally accumulated
        kernel energy and the host recompute.
        """
        rng = np.random.default_rng(0)
        n = 512
        model = XqmxModel.binary(n)
        for i in range(n):
            for j in range(i + 1, n):
                if rng.random() < 0.25:
                    model.set_quad(i, j, 1)

        solver = _metal(algorithm="sa", num_reads=10, num_sweeps=100, seed=42)
        result = solver.solve(model)

        assert float(result.metadata["params"]["raw_energy"]) == float(result.energy)


# ---------------------------------------------------------------------------
# Selectors and the solve() template's keyword checks
# ---------------------------------------------------------------------------


def _raise_no_cuda_device() -> int:
    """Stand in for cupy's getDeviceCount, whose CUDARuntimeError subclasses RuntimeError."""
    raise RuntimeError("cudaErrorNoDevice: no CUDA-capable device is detected")


class TestEngineAuto:
    """engine="auto" runs the first engine that finds a GPU: CUDA, then Metal."""

    @staticmethod
    def _engine(solver: Solver) -> str:
        return solver.solve(XqmxModel.binary(2), num_reads=2, num_sweeps=4).metadata["params"]["engine"]

    def test_picks_cuda(self, mock_cupy_env, monkeypatch) -> None:
        monkeypatch.setitem(sys.modules, "Metal", None)
        assert self._engine(SolverGPU(engine="auto", seed=1)) == "cuda"

    def test_prefers_cuda_over_metal(self, mock_cupy_env, mock_metal_env) -> None:
        assert self._engine(SolverGPU(engine="auto", seed=1)) == "cuda"

    def test_picks_metal_without_cupy(self, mock_metal_env, monkeypatch) -> None:
        monkeypatch.setitem(sys.modules, "cupy", None)
        assert self._engine(SolverGPU(engine="auto", seed=1)) == "metal"

    @pytest.mark.parametrize("device_count", [lambda: 0, _raise_no_cuda_device])
    def test_picks_metal_without_a_cuda_device(self, device_count, mock_cupy_env, mock_metal_env, monkeypatch) -> None:
        monkeypatch.setattr(sys.modules["cupy"].cuda.runtime, "getDeviceCount", device_count)
        assert self._engine(SolverGPU(engine="auto", seed=1)) == "metal"

    def test_gibbs_reaches_metal(self, mock_metal_env, monkeypatch) -> None:
        """CUDA has no gibbs kernel; that must not stop a Metal host from running it."""
        monkeypatch.setitem(sys.modules, "cupy", None)
        assert self._engine(SolverGPU(engine="auto", algorithm="gibbs", seed=1)) == "metal"

    def test_unsupported_algorithm_is_not_a_missing_gpu(self, mock_cupy_env, mock_metal_env) -> None:
        """The hardware picks the engine; the algorithm does not redirect to another one."""
        with pytest.raises(ValueError, match="not available in-process on the CUDA engine"):
            SolverGPU(engine="auto", algorithm="gibbs")

    def test_no_engine_names_both_probes(self, monkeypatch) -> None:
        monkeypatch.setitem(sys.modules, "cupy", None)
        monkeypatch.setitem(sys.modules, "Metal", None)
        with pytest.raises(RuntimeError, match="No usable GPU engine") as excinfo:
            SolverGPU(engine="auto")
        message = str(excinfo.value)
        assert "cuda: cupy is not installed" in message
        assert "metal: Metal is not installed" in message

    def test_no_engine_reports_missing_devices(self, mock_cupy_env, mock_metal_env, monkeypatch) -> None:
        monkeypatch.setattr(sys.modules["cupy"].cuda.runtime, "getDeviceCount", _raise_no_cuda_device)
        monkeypatch.setattr(sys.modules["Metal"], "MTLCreateSystemDefaultDevice", lambda: None)
        with pytest.raises(RuntimeError, match="No usable GPU engine") as excinfo:
            SolverGPU(engine="auto")
        message = str(excinfo.value)
        assert "cudaErrorNoDevice" in message
        assert "No Metal GPU detected" in message

    def test_gpu_registry_key(self, mock_metal_env, monkeypatch) -> None:
        """'gpu' has the read and sweep budget of 'cuda' and 'metal', and takes a seed."""
        monkeypatch.setitem(sys.modules, "cupy", None)
        defaults = build_solver("gpu", seed=7)._impl.defaults
        assert defaults == build_solver("metal", seed=7)._impl.defaults
        assert (defaults["num_reads"], defaults["num_sweeps"], defaults["seed"]) == (200, 2000, 7)


class TestSelectors:
    """algorithm, engine and mode accept only what runs in-process."""

    def test_cpu_rejects_unknown_algorithm(self) -> None:
        with pytest.raises(ValueError, match="'gibbs' is not available in-process on CPU"):
            SolverCPU(algorithm="gibbs")

    def test_cuda_rejects_gibbs(self, mock_cupy_env) -> None:
        with pytest.raises(ValueError, match="not available in-process on the CUDA engine"):
            _cuda(algorithm="gibbs")

    def test_metal_rejects_unknown_algorithm(self, mock_metal_env) -> None:
        with pytest.raises(ValueError, match="not available in-process on the Metal engine"):
            _metal(algorithm="msa")

    def test_engine_is_required(self) -> None:
        with pytest.raises(TypeError, match="engine"):
            SolverGPU()

    def test_unknown_engine_rejected(self) -> None:
        with pytest.raises(ValueError, match="Unsupported engine 'rocm'"):
            SolverGPU(engine="rocm")

    def test_algorithm_checked_before_the_engine_import(self, monkeypatch) -> None:
        """An unsupported algorithm is reported as such, not as a missing CuPy."""
        monkeypatch.setitem(sys.modules, "cupy", None)
        with pytest.raises(ValueError, match="not available in-process on the CUDA engine"):
            _cuda(algorithm="gibbs")

    def test_metal_records_gibbs(self, mock_metal_env) -> None:
        result = _metal(algorithm="gibbs", num_reads=4, num_sweeps=10, seed=1).solve(XqmxModel.binary(2))
        assert result.metadata["params"]["algorithm"] == "gibbs"
        assert result.metadata["params"]["engine"] == "metal"

    def test_no_cuda_device_is_a_runtime_error(self, mock_cupy_env, monkeypatch) -> None:
        """CuPy raises, rather than returning 0, on a host without a CUDA device."""
        monkeypatch.setattr(sys.modules["cupy"].cuda.runtime, "getDeviceCount", _raise_no_cuda_device)
        with pytest.raises(RuntimeError, match="No usable NVIDIA CUDA GPU.*cudaErrorNoDevice"):
            _cuda()

    def test_unknown_mode_rejected(self) -> None:
        with pytest.raises(ValueError, match="hybrid modes are not available yet"):
            SolverDWave(mode="hybrid")

    def test_unknown_constructor_param_rejected(self) -> None:
        with pytest.raises(TypeError, match="num_raeds"):
            SolverCPU(num_raeds=5)


class TestUnknownSolveKeyword:
    """solve() rejects a per-call keyword the implementation does not take."""

    def test_error_names_key_solver_and_accepted_keys(self) -> None:
        model = XqmxModel.binary(2)
        with pytest.raises(TypeError) as exc:
            SolverCPU(seed=1).solve(model, num_raeds=5)
        message = str(exc.value)
        assert "'num_raeds'" in message
        assert "SolverCPU.solve()" in message
        assert "num_reads, num_sweeps, num_sweeps_per_beta, seed" in message

    def test_rejected_before_running(self, mock_cupy_env) -> None:
        solver = _cuda()
        solver._impl.run = MagicMock()
        with pytest.raises(TypeError, match="'algorithm'"):
            solver.solve(XqmxModel.binary(2), algorithm="sa")
        solver._impl.run.assert_not_called()


class TestDWaveOceanAllowlist:
    """SolverDWave forwards chain_strength and auto_scale and records them."""

    def test_forwarded_and_recorded(self, mock_dwave_system, monkeypatch) -> None:
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        solver = SolverDWave(chain_strength=2.5)
        result = solver.solve(XqmxModel.binary(2), auto_scale=False)

        call_kwargs = mock_dwave_system["composite"].sample.call_args.kwargs
        assert call_kwargs["chain_strength"] == 2.5
        assert call_kwargs["auto_scale"] is False
        assert result.metadata["params"]["chain_strength"] == 2.5
        assert result.metadata["params"]["auto_scale"] is False

    def test_unset_params_not_forwarded(self, mock_dwave_system, monkeypatch) -> None:
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        result = SolverDWave().solve(XqmxModel.binary(2))

        call_kwargs = mock_dwave_system["composite"].sample.call_args.kwargs
        assert "chain_strength" not in call_kwargs
        assert "auto_scale" not in call_kwargs
        assert set(result.metadata["params"]) == {"mode", "solver", "qpu_timing", "annealing_time", "raw_energy"}

    def test_other_ocean_params_rejected(self, mock_dwave_system, monkeypatch) -> None:
        monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
        with pytest.raises(TypeError, match="'answer_mode'"):
            SolverDWave().solve(XqmxModel.binary(2), answer_mode="raw")
        with pytest.raises(TypeError, match="answer_mode"):
            SolverDWave(answer_mode="raw")
        mock_dwave_system["composite"].sample.assert_not_called()


# ---------------------------------------------------------------------------
# Metadata contract across the registry
# ---------------------------------------------------------------------------

# Hardware each registered solver needs mocked. SolverQuip keeps its own
# metadata until QUI-1608 brings it under the contract.
_MOCKS = {
    "cpu": None,
    "cuda": "mock_cupy_env",
    "metal": "mock_metal_env",
    "gpu": "mock_cupy_env",
    "dwave": "mock_dwave_system",
}
# The selectors each registered solver records in params.
_SELECTORS = {
    "cpu": {"algorithm": "sa"},
    "cuda": {"algorithm": "sa", "engine": "cuda"},
    "metal": {"algorithm": "sa", "engine": "metal"},
    "gpu": {"algorithm": "sa", "engine": "cuda"},
    "dwave": {"mode": "qpu"},
}


@pytest.mark.parametrize("name", sorted(set(SOLVERS) - {"quip"}))
def test_registered_solver_metadata_is_seed_reads_params(name, request, monkeypatch) -> None:
    """Every registered solver except SolverQuip returns exactly seed, reads and params."""
    if _MOCKS[name] is not None:
        request.getfixturevalue(_MOCKS[name])
    monkeypatch.setenv("DWAVE_API_TOKEN", "test-token")
    model = XqmxModel.binary(2)
    model.set_linear(0, 1)

    result = build_solver(name, seed=1).solve(model)

    assert set(result.metadata) == {"seed", "reads", "params"}
    params = result.metadata["params"]
    assert {key: params.get(key) for key in ("algorithm", "engine", "mode") if key in params} == _SELECTORS[name]
