"""Independent full LP oracle and IEEE 118-bus N-1 option scan."""
import json
import platform
import statistics
import subprocess
import time
from pathlib import Path

import numpy as np
import scipy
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
    for t, cls in enumerate(["On", "Off"]):
        for a, cap in scenarios:
            for sign in (1, -1):
                nodes.extend((t, v) for v in sign*a@h)
                limits.extend(np.array(cap)[:, t])
                rows.extend((cls, v) for v in sign*a)

    def column(b):
        kind, (i, j) = next(iter(b["right"].items()))
        flow = np.eye(len(h))[i]*j if kind == "Flowgate" else h[:, i]-h[:, j]
        vec = np.array([r@flow if b["class"] in (cls, "All") else 0.
                        for cls, r in rows])
        return np.maximum(vec, 0) if kind == "Option" else vec

    out = json.loads(subprocess.check_output(["target/release/ftrclear"],
                                             input=json.dumps(case).encode()))
    rhs = np.array(limits, dtype=float)
    for b in case.get("existing", []):
        rhs -= b["mw"]*column(b)
    for stage in ("stage_1a", "stage_1b"):
        for b, x in zip(case.get(stage, []), out[stage]):
            assert abs(x-b["mw"]) < 1e-7
            rhs -= x*column(b)
    for bids, result in zip(case["rounds"], out["rounds"]):
        mat = np.column_stack([column(b) for b in bids])
        lp = linprog([-b["value"] for b in bids], A_ub=mat, b_ub=rhs,
                     bounds=[(0, b["mw"]) for b in bids], method="highs")
        assert lp.success
        np.testing.assert_allclose(result["surplus"], -lp.fun, atol=1e-7)
        x = np.array(result["mw"])
        np.testing.assert_allclose(result["surplus"], x@[b["value"] for b in bids], atol=1e-7)
        assert x.min() >= -1e-7 and np.all(x <= np.array([b["mw"] for b in bids])+1e-7)
        if not unique:
            # Degenerate LPs may yield different prices. Verify the returned
            # dual certificate against every column of the independent matrix.
            mu_rust = np.zeros(len(rows))
            for cut, price in result["constraints"]:
                index = ((cut["period"]*len(scenarios)+cut["scenario"])*2
                         + int(cut["direction"] < 0))*len(h)+cut["line"]
                mu_rust[index] = price
            assert mu_rust.min() >= -1e-7
            reduced = np.array([b["value"] for b in bids])-mu_rust@mat
            upper = [b["mw"] for b in bids]
            np.testing.assert_allclose(mu_rust@rhs + np.maximum(reduced, 0)@upper,
                                       -lp.fun, atol=1e-7)
            rhs -= mat@x
            assert rhs.min() >= -1e-7
            continue
        np.testing.assert_allclose(x, lp.x, atol=1e-7)
        mu = -lp.ineqlin.marginals
        np.testing.assert_allclose(result["prices"], mu@mat, atol=1e-7)
        nodal = np.zeros((2, h.shape[1]))
        for (t, row), shadow in zip(nodes, mu):
            nodal[t] -= row*shadow
        np.testing.assert_allclose(result["nodal"], nodal, atol=1e-7)
        rhs -= mat@x
        assert rhs.min() >= -1e-7


def network():
    src = Path("benchmarks/case118.m").read_text()

    def table(name):
        body = src.split("mpc."+name+" = [")[1].split("];")[0]
        return np.array([[float(v) for v in line.split()]
                         for line in body.strip().split(";") if line.strip()])

    br, bus, gen = map(table, ["branch", "bus", "gen"])
    eye = np.eye(len(bus))
    incidence = eye[br[:, 0].astype(int)-1]-eye[br[:, 1].astype(int)-1]
    b = incidence / (br[:, 3]*np.where(br[:, 8], br[:, 8], 1))[:, None]
    h = np.zeros_like(b)
    h[:, 1:] = b[:, 1:]@np.linalg.inv((incidence.T@b)[1:, 1:])
    transfer = h@incidence.T
    denom = 1-np.diag(transfer)
    keep = np.flatnonzero(abs(denom) > 1e-8)
    lodf = (transfer[:, keep]/denom[keep]).T
    lodf[np.arange(len(keep)), keep] = -1
    pairs = [(i, j) for i in np.unique(gen[:, 0].astype(int)-1)
             for j in np.flatnonzero(bus[:, 2] > 0) if i != j]
    i, j = zip(*pairs)
    # Unit transfers on a binary grid keep even the grand totals exact.
    def grid(a):
        return np.ascontiguousarray(np.rint(a*8192)/8192)
    return grid(h[:, i]-h[:, j]), keep, grid(lodf)


def benchmark():
    flows, keep, lodf = network()
    m, n = flows.shape
    with open("target/flows.bin", "wb") as f:
        np.array([m, n, len(keep)], dtype=float).tofile(f)
        flows.tofile(f)
        np.column_stack([keep, lodf]).tofile(f)
    work = np.empty_like(flows)
    tmp = np.empty_like(flows)
    samples = []
    for run in range(10):
        start = time.perf_counter()
        p = q = 0.
        for k, d in zip(keep, lodf):
            np.multiply(d[:, None], flows[k], out=work)
            work += flows
            p += np.maximum(work, 0, out=tmp).sum()
            q -= np.minimum(work, 0, out=tmp).sum()
        samples.append(time.perf_counter()-start)
    timings = {"numpy": samples[1:]}
    checks = {"numpy": [p, q]}
    for name, path in [("rust", "target/release/sft-bench"), ("clang", "target/reference")]:
        lines = subprocess.check_output([path], text=True).splitlines()
        records = [list(map(float, line.split())) for line in lines]
        assert len(records) == 9 and all(r[1:] == [p, q] for r in records), records
        timings[name] = [r[0] for r in records]
        checks[name] = records[0][1:]
    med = {k: statistics.median(v) for k, v in timings.items()}
    versions = {cmd: subprocess.check_output([cmd, "--version"], text=True).splitlines()[0]
                for cmd in ["clang", "rustc", "cargo"]}
    cpu = platform.processor()
    if platform.system() == "Darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    result = dict(host=platform.platform(), cpu=cpu, python=platform.python_version(),
                  numpy=np.__version__, scipy=scipy.__version__, compilers=versions,
                  lines=m, options=n, outages=len(keep), warmups=1, runs=9,
                  seconds=timings, median_seconds=med, checksums=checks,
                  rust_speedup={k: v/med["rust"] for k, v in med.items() if k != "rust"})
    print(json.dumps(result, indent=2))
    Path("benchmarks/results.json").write_text(json.dumps(result, indent=2)+"\n")


if __name__ == "__main__":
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
                bids.append({"right": {kind: path}, "class": ["All", "On", "Off"][(i//3)%3],
                             "mw": float(rng.uniform(1, 50)), "value": float(rng.uniform(-5, 20))})
            rounds.append(bids)
        oracle(dict(case, rounds=rounds), unique=False)
    print("SciPy full-matrix LP parity passed for 26 rounds")
    benchmark()
