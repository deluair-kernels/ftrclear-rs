"""Full LP oracle and same-host hourly transfer stress replay."""

import argparse
import hashlib
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import time
from datetime import UTC, datetime
from pathlib import Path

import numpy as np
import pandas as pd
import scipy
import scipy.linalg
import scipy.sparse
from scipy.optimize import linprog


def oracle(case, unique=True):
    net = case["network"]
    h = np.array(net["ptdf"])
    scenarios = [(np.eye(len(h)), net["limits"])]
    for o in net["outages"]:
        a = np.eye(len(h))
        a[:, o["line"]] += o["lodf"]
        scenarios.append((a, o["limits"]))
    rows, limits, nodes = [], [], []
    indices = {}
    for t, cls in enumerate(["On", "Off"]):
        for scenario, (a, cap) in enumerate(scenarios):
            for sign in (1, -1):
                for line, v in enumerate(sign * a):
                    if scenario and line == net["outages"][scenario - 1]["line"]:
                        continue
                    indices[t, scenario, line, sign] = len(rows)
                    nodes.append((t, v @ h))
                    limits.append(cap[line][t])
                    rows.append((cls, v))

    def cut_index(c):
        return indices[c["period"], c["scenario"], c["line"], c["direction"]]

    def column(b):
        kind, (i, j) = next(iter(b["right"].items()))
        flow = np.eye(len(h))[i] * j if kind == "Flowgate" else h[:, i] - h[:, j]
        vec = np.array(
            [r @ flow if b["class"] in (cls, "All") else 0.0 for cls, r in rows]
        )
        return np.maximum(vec, 0) if kind == "Option" else vec

    out = json.loads(
        subprocess.check_output(
            ["target/release/ftrclear"], input=json.dumps(case).encode()
        )
    )
    rhs = np.array(limits, dtype=float)
    for b in case.get("existing", []):
        rhs -= b["mw"] * column(b)
    for k, stage in enumerate(("stage_1a", "stage_1b")):
        bids = case.get(stage, [])
        if not bids:
            continue
        a = np.column_stack([column(b) for b in bids])
        cap = np.array([b["mw"] for b in bids])
        n = len(cap)
        rows_floor = np.block(
            [[a, np.zeros((len(rhs), 1))], [-np.eye(n), cap[:, None]]]
        )
        floor = linprog(
            np.r_[np.zeros(n), -1],
            A_ub=rows_floor,
            b_ub=np.r_[rhs, np.zeros(n)],
            bounds=[*(zip(np.zeros(n), cap)), (0, 1)],
        )
        assert floor.success
        volume = linprog(
            -np.ones(n), A_ub=a, b_ub=rhs, bounds=list(zip(-floor.fun * cap, cap))
        )
        assert volume.success
        awards = np.array(out[stage])
        assert np.all(awards <= cap + 1e-8)
        assert abs(awards.sum() + volume.fun) < 1e-8
        assert abs(min(awards / cap) + floor.fun) < 1e-8
        assert abs(out["arr_min_fill"][k] + floor.fun) < 1e-8
        rhs -= a @ awards
        assert min(rhs) >= -1e-8
    for bids, result in zip(case["rounds"], out["rounds"]):
        mat = np.column_stack([column(b) for b in bids])
        lp = linprog(
            [-b["value"] for b in bids],
            A_ub=mat,
            b_ub=rhs,
            bounds=[(0, b["mw"]) for b in bids],
            method="highs",
        )
        assert lp.success
        np.testing.assert_allclose(result["surplus"], -lp.fun, rtol=0, atol=1e-8)
        x = np.array(result["mw"])
        np.testing.assert_allclose(
            result["surplus"], x @ [b["value"] for b in bids], rtol=0, atol=1e-8
        )
        assert x.min() >= -1e-7 and np.all(
            x <= np.array([b["mw"] for b in bids]) + 1e-7
        )
        assert abs(x @ result["prices"] - result["congestion_charge"]) < 1e-8
        assert result["duality_gap"] < 1e-8
        assert abs(result["min_margin"] - min(rhs - mat @ x)) < 1e-8
        assert (
            abs(
                result["min_margin"]
                - (rhs - mat @ x)[cut_index(result["limiting_cut"])]
            )
            < 1e-8
        )
        if not unique:
            # Degenerate LPs may yield different prices. Verify the returned
            # dual certificate against every column of the independent matrix.
            mu_rust = np.zeros(len(rows))
            for cut, price in result["constraints"]:
                mu_rust[cut_index(cut)] = price
            assert mu_rust.min() >= -1e-7
            reduced = np.array([b["value"] for b in bids]) - mu_rust @ mat
            upper = [b["mw"] for b in bids]
            np.testing.assert_allclose(
                mu_rust @ rhs + np.maximum(reduced, 0) @ upper,
                -lp.fun,
                rtol=0,
                atol=1e-8,
            )
            rhs -= mat @ x
            assert rhs.min() >= -1e-7
            continue
        np.testing.assert_allclose(x, lp.x, rtol=0, atol=1e-8)
        mu = -lp.ineqlin.marginals
        np.testing.assert_allclose(result["prices"], mu @ mat, rtol=0, atol=1e-8)
        nodal = np.zeros((2, h.shape[1]))
        for (t, row), shadow in zip(nodes, mu):
            nodal[t] -= row * shadow
        np.testing.assert_allclose(result["nodal"], nodal, rtol=0, atol=1e-8)
        rhs -= mat @ x
        assert rhs.min() >= -1e-7


CLI = "target/release/ftrclear"
RUNS = 9
TOL = 1e-10
WORKERS = min(8, os.cpu_count() or 1)
FILES = {
    "data/ercot_hourly_2025.csv": "7ff15391e0ea0ff50f24298d3a98f6972095cd49f5e2ae492b4737e8905de84b",
    "data/pjm_hourly_2025.csv": "3371983e72c79b7cb89eba35afe283fd5b2a920195d5895cc5626bee0bb9aa17",
    "data/interchange_2025.csv.gz": "276dd3007575d85eaec6849d7f5cab55671dcd93ba35607198785f4e91080dbf",
    "benchmarks/case118.m": "96a29ba9979e1decbd55f49a365cbda59caf3389d93df707d2f199f0d0cb2343",
}


def empirical():
    for path, digest in FILES.items():
        assert hashlib.sha256(Path(path).read_bytes()).hexdigest() == digest, path
    summary = {}
    for key in ("ercot", "pjm"):
        path = f"data/{key}_hourly_2025.csv"
        result = json.loads(subprocess.check_output([CLI, "balance", path]))
        frame = pd.read_csv(path)
        assert len(frame) == result["rows"] == 8760 and not result["skipped"]
        for col in ("demand", "wind", "solar"):
            assert result[col + "_mwh"] == math.fsum(frame[col + "_mw"])
        for name, series in (
            ("peak", frame.demand_mw),
            ("peak_net", frame.demand_mw - frame.wind_mw - frame.solar_mw),
        ):
            assert result[name + "_mw"] == series.max()
            assert result[name + "_lst"] == frame.lst_timestamp[series.idxmax()]
        summary[key] = result
    path = "data/interchange_2025.csv.gz"
    raw = pd.read_csv(path)
    panel = raw.pivot(index="utc_end", columns=["reporter", "neighbor"], values="mw")
    complete = panel.dropna().sort_index(axis=1)
    info = json.loads(subprocess.check_output([CLI, "interchange", path]))
    assert info["paths"] == [list(pair) for pair in complete.columns]
    assert info["missing"] == raw.mw.isna().sum() and info["rows"] == len(raw)
    assert info["complete_hours"] == len(complete)
    assert info["incomplete_hours"] == len(panel) - len(complete)
    summary["interchange"] = info
    return summary, complete


def network(capacity):
    src = Path("benchmarks/case118.m").read_text()

    def table(name):
        body = src.split("mpc." + name + " = [")[1].split("];")[0]
        return np.array(
            [
                [float(v) for v in line.split()]
                for line in body.strip().split(";")
                if line.strip()
            ]
        )

    br, bus, gen = map(table, ["branch", "bus", "gen"])
    assert np.all(br[:, 10] == 1) and np.all(br[:, 5] == 0)
    np.testing.assert_array_equal(bus[:, 0], np.arange(1, len(bus) + 1))
    taps = np.where(br[:, 8], br[:, 8], 1.0)
    branches = [
        {
            "from": int(line[0]) - 1,
            "to": int(line[1]) - 1,
            "reactance": line[3],
            "tap": tap,
            "limits": [capacity] * 2,
            "emergency": [capacity] * 2,
        }
        for line, tap in zip(br, taps)
    ]
    grid = {"buses": len(bus), "slack": 0, "branches": branches}
    dc = json.loads(
        subprocess.check_output([CLI, "dc", "-"], input=json.dumps(grid).encode())
    )
    net = dc["network"]
    eye = np.eye(len(bus))
    incidence = eye[br[:, 0].astype(int) - 1] - eye[br[:, 1].astype(int) - 1]
    b = incidence / (br[:, 3] * taps)[:, None]
    h = np.zeros_like(b)
    x, _, rank, _ = scipy.linalg.lstsq(
        (incidence.T @ b)[1:, 1:], b[:, 1:].T, lapack_driver="gelsy"
    )
    assert rank == dc["rank"] == len(bus) - 1
    h[:, 1:] = x.T
    transfer = h @ incidence.T
    denom = 1 - np.diag(transfer)
    keep = np.flatnonzero(abs(denom) > 1e-8)
    lodf = (transfer[:, keep] / denom[keep]).T
    lodf[np.arange(len(keep)), keep] = -1
    assert list(keep) == [o["line"] for o in net["outages"]]
    diagnostics = {k: v for k, v in dc.items() if k != "network"}
    for name, actual, expected in [
        ("ptdf", net["ptdf"], h),
        ("lodf", [o["lodf"] for o in net["outages"]], lodf),
    ]:
        err = np.max(abs(np.array(actual) - expected))
        assert err <= TOL, (name, err)
        diagnostics[name + "_max_abs_diff"] = float(err)
    return net, np.unique(gen[gen[:, 7] > 0, 0].astype(int) - 1), diagnostics


def prepare(panel):
    mw = np.ascontiguousarray(panel.to_numpy().T)
    cap = float(np.abs(mw).mean())
    net, generators, diag = network(cap)
    names = sorted({name for pair in panel.columns for name in pair})
    indices = np.linspace(0, len(generators) - 1, len(names), dtype=int)
    buses = dict(zip(names, generators[indices].tolist()))
    Path("target/buses.json").write_text(json.dumps(buses))
    h = np.asarray(net["ptdf"])
    base = np.column_stack([h[:, buses[a]] - h[:, buses[b]] for a, b in panel.columns])
    states = [base]
    shifts = []
    for o in net["outages"]:
        k = o["line"]
        shifts.extend((line, k, d) for line, d in enumerate(o["lodf"]) if line != k)
        states.append(np.delete(base + np.outer(o["lodf"], base[k]), k, axis=0))
    coeff = np.vstack(states)
    pos, neg = np.maximum(mw, 0), np.maximum(-mw, 0)
    bids, cols = [], []
    for j, (a, b) in enumerate(panel.columns):
        for x, y, v, sign in [(a, b, pos[j], 1), (b, a, neg[j], -1)]:
            if v.max() == 0:
                continue
            bids.append(
                {
                    "right": {"Option": [buses[x], buses[y]]},
                    "class": "On",
                    "mw": float(v.max()),
                    "value": float(v.mean() / v.max()),
                }
            )
            cols.append(sign * coeff[:, j])
    case = {"network": net, "rounds": [bids]}
    Path("target/auction.json").write_text(json.dumps(case))
    cost = np.array([b["value"] for b in bids])
    upper = np.array([b["mw"] for b in bids])
    signed = np.column_stack(cols)
    matrix = np.maximum(np.vstack([signed, -signed]), 0)
    matrix[matrix <= 1e-12] = 0
    mat = scipy.sparse.csr_matrix(matrix)
    rhs = np.full(mat.shape[0], cap)
    with open("target/inputs.bin", "wb") as f:
        np.array(
            [len(coeff), mw.shape[1], len(mw), len(cost), len(rhs), mat.nnz, len(h)],
            dtype=np.int32,
        ).tofile(f)
        for arr in [
            pos,
            neg,
            coeff,
            np.array(shifts),
            cost,
            upper,
            rhs,
            mat.indptr,
            mat.indices,
            mat.data,
        ]:
            arr.tofile(f)
    meta = {
        "buses": buses,
        "dc": diag,
        "lines": len(h),
        "outages": len(states) - 1,
        "states": len(coeff),
        "hourly_transfers": mw.size,
        "capacity_mw": cap,
        "bids": len(cost),
        "full_lp_rows": len(rhs),
        "nonzeros": mat.nnz,
    }
    return meta, (pos, neg, coeff), (cost, upper, mat, rhs)


def compiled(engine, path, states, cols):
    lines = subprocess.check_output([path, str(WORKERS)], text=True).splitlines()
    if engine == "clang":
        Path("target/highs.version").write_text(lines[0].split()[1])
    screen = [float(r.split()[1]) for r in lines if r.startswith("screen ")]
    clear = np.array(
        [list(map(float, r.split()[1:])) for r in lines if r.startswith("clear ")]
    )
    assert len(screen) == len(clear) == RUNS
    data = np.fromfile(f"target/{engine}.bin")
    peaks = data[: RUNS * states * 2].reshape(RUNS, states, 2)
    awards = data[RUNS * states * 2 :].reshape(RUNS, cols)
    return screen, peaks, clear, awards


def python_engine(inputs, lp):
    pos, neg, h = inputs
    # The two opposite exercise sets share one nonnegative matrix product.
    factors = np.hstack([np.maximum(h, 0), np.maximum(-h, 0)])
    x = np.block([[pos, neg], [neg, pos]])
    block = 128
    tmp = np.empty((block, x.shape[1]))
    peaks = np.empty((len(h), 2))
    screen, clear = [], []
    ref, awards = None, None
    for run in range(RUNS + 1):
        t = time.perf_counter_ns()
        for i in range(0, len(h), block):
            a = factors[i : i + block]
            dest = tmp[: len(a)]
            np.matmul(a, x, out=dest)
            np.max(dest.reshape(len(a), 2, -1), axis=2, out=peaks[i : i + block])
        elapsed = (time.perf_counter_ns() - t) * 1e-6
        if run:
            screen.append(elapsed)
            np.testing.assert_array_equal(ref, peaks)
        else:
            ref = peaks.copy()
    cost, upper, mat, rhs = lp
    bounds = np.column_stack([np.zeros(len(cost)), upper])
    for run in range(RUNS + 1):
        t = time.perf_counter_ns()
        result = linprog(
            -cost,
            A_ub=mat,
            b_ub=rhs,
            bounds=bounds,
            method="highs",
            options={
                "primal_feasibility_tolerance": 1e-9,
                "dual_feasibility_tolerance": 1e-9,
            },
        )
        elapsed = (time.perf_counter_ns() - t) * 1e-6
        assert result.success, result.message
        if run:
            clear.append([elapsed, -result.fun])
            np.testing.assert_array_equal(awards, result.x)
        else:
            awards = result.x.copy()
    return screen, ref[None], np.array(clear), awards[None]


def regressions():
    case = json.loads(Path("examples/auction.json").read_text())
    oracle(case)
    rng = np.random.default_rng(1992)
    for _ in range(12):
        rounds = []
        for _ in range(2):
            bids = []
            for i in range(25):
                kind = ["Obligation", "Option", "Flowgate"][i % 3]
                path = rng.choice(3, size=2, replace=False).tolist()
                if kind == "Flowgate":
                    path[1] = int(rng.choice([-1, 1]))
                bids.append(
                    {
                        "right": {kind: path},
                        "class": ["All", "On", "Off"][(i // 3) % 3],
                        "mw": float(rng.uniform(1, 50)),
                        "value": float(rng.uniform(-5, 20)),
                    }
                )
            rounds.append(bids)
        oracle(dict(case, rounds=rounds), unique=False)
    partial = dict(
        case, stage_1b=[dict(b, mw=b["mw"] * 10) for b in case["stage_1b"]] * 2
    )
    oracle(partial, unique=False)
    print(
        "SciPy verified 28 rounds and both ARR stages, including a binding common floor."
    )


def host_info():
    from scipy.optimize._highspy import _core as core

    def first(*cmd):
        return subprocess.check_output(cmd, text=True).splitlines()[0]

    cpu, ram, cores = platform.processor(), None, None
    if platform.system() == "Darwin":
        cpu = first("sysctl", "-n", "machdep.cpu.brand_string")
        ram = int(first("sysctl", "-n", "hw.memsize"))
        cores = int(first("sysctl", "-n", "hw.physicalcpu"))
    return {
        "os": platform.platform(),
        "cpu": cpu,
        "physical_cores": cores,
        "logical_cpus": os.cpu_count(),
        "memory_bytes": ram,
        "python": platform.python_version(),
        "numpy": np.__version__,
        "pandas": pd.__version__,
        "scipy": scipy.__version__,
        "blas": np.__config__.CONFIG["Build Dependencies"]["blas"]["name"],
        "scipy_highs": ".".join(
            str(getattr(core, "HIGHS_VERSION_" + k))
            for k in ("MAJOR", "MINOR", "PATCH")
        ),
        "rustc": first("rustc", "--version"),
        "cargo": first("cargo", "--version"),
        "native_highs": Path("target/highs.version").read_text(),
        "clang": first("clang", "--version"),
        "clang_flags": "-O3 " + os.environ["FTR_CPU_FLAG"],
        "rustflags": os.environ["RUSTFLAGS"].strip(),
        "rscript": shutil.which("Rscript"),
    }


def summarize(timings, checks, errors):
    med = {k: statistics.median(v) for k, v in timings.items()}
    for name, samples in timings.items():
        assert len(samples) == RUNS and all(math.isfinite(x) and x > 0 for x in samples)
        assert errors[name] <= TOL, (name, errors[name])
    return {
        "samples_ms": timings,
        "median_ms": med,
        "rust_speedup": {k: v / med["rust"] for k, v in med.items()},
        "checksums": checks,
        "checksum_abs_diff_vs_rust": {
            k: np.abs(np.array(v) - checks["rust"]).tolist() for k, v in checks.items()
        },
        "max_abs_diff_vs_rust": errors,
    }


def benchmark():
    empirical_results, panel = empirical()
    meta, inputs, lp = prepare(panel)
    results = {}
    for name, path in [
        ("rust", "target/release/sft-bench"),
        ("clang", "target/reference"),
    ]:
        results[name] = compiled(name, path, meta["states"], meta["bids"])
    results["python"] = python_engine(inputs, lp)
    screen, clear = {}, {}
    peak_checks, lp_checks = {}, {}
    peak_diff, lp_diff = {}, {}
    cost, upper, a, rhs = lp
    _, reference, certificate, awards = results["rust"]
    for name, (times, peaks, solves, mw) in results.items():
        screen[name] = times
        clear[name] = solves[:, 0].tolist()
        peak_checks[name] = [math.fsum(col) / len(col) for col in peaks[0].T]
        lp_checks[name] = [float(solves[0, 1]), math.fsum(mw[0])]
        peak_diff[name] = float(np.max(np.abs(peaks - reference[0])))
        lp_diff[name] = float(
            max(
                np.max(abs(mw - awards[0])),
                np.max(abs(solves[:, 1] - certificate[0, 1])),
            )
        )
        assert np.max(abs(mw @ cost - solves[:, 1])) <= TOL
        assert np.max(a @ mw.T - rhs[:, None]) <= TOL
        assert np.min(mw) >= -TOL and np.max(mw - upper) <= TOL
        for checks in [peak_checks, lp_checks]:
            assert np.max(abs(np.array(checks[name]) - checks["rust"])) <= TOL
    assert np.max(np.abs(certificate[:, 2:4])) <= TOL
    meta.update(
        rust_solves=int(certificate[0, 4]),
        rust_min_margin_mw=certificate[0, 2],
        rust_duality_gap=certificate[0, 3],
    )
    return {
        "measured_utc": datetime.now(UTC).isoformat(timespec="seconds"),
        "host": host_info(),
        "sha256": FILES,
        "empirical": empirical_results,
        "workload": meta,
        "warmups": 1,
        "runs": RUNS,
        "native_screen_workers": WORKERS,
        "absolute_tolerance": TOL,
        "screen": summarize(screen, peak_checks, peak_diff),
        "clear": summarize(clear, lp_checks, lp_diff),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--record",
        action="store_true",
        help="replace benchmarks/results.json after parity passes",
    )
    args = parser.parse_args()
    regressions()
    result = benchmark()
    for task in ["screen", "clear"]:
        print(
            task,
            result[task]["median_ms"],
            "max abs difference",
            result[task]["max_abs_diff_vs_rust"],
        )
    path = Path("benchmarks/results.json" if args.record else "target/results.json")
    path.write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
