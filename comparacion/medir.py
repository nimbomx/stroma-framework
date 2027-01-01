#!/usr/bin/env python3
"""Measures the shop, or two builds of it one after another: medir.py [PROGRAM...] [--escenarios uno,lista] [--rondas 3]

BASE_URL is the database, already loaded with datos.sql. It needs wrk, taskset and psql.
"""
import argparse, collections, json, os, statistics, subprocess, time, urllib.request

AQUI = os.path.dirname(os.path.abspath(__file__))
TICK = os.sysconf("SC_CLK_TCK")
PUERTO = "8100"
abrir = urllib.request.build_opener(urllib.request.ProxyHandler({})).open

def sql(texto):
    return subprocess.run(["psql", "-qAt", os.environ["BASE_URL"], "-c", texto], capture_output=True, text=True).stdout.strip()

def cpu(raiz):
    """Seconds of processor used by a process and its children, the finished ones included."""
    total = 0
    for p in filter(str.isdigit, os.listdir("/proc")):
        try: c = open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()
        except OSError: continue
        if raiz in (int(p), int(c[1])): total += sum(map(int, c[11:15]))
    return total / TICK

def arrancar(programa, o):
    t = time.perf_counter()
    entorno = {**os.environ, "PUERTO": PUERTO, "CONEXIONES": str(o.conexiones), "RUST_LOG": "warn"}
    p = subprocess.Popen(["taskset", "-c", o.nucleos, programa], env=entorno)
    while True:
        try:
            abrir(f"http://127.0.0.1:{PUERTO}/api/productos/1", timeout=2).read()
            return p, (time.perf_counter() - t) * 1000
        except OSError:
            if p.poll() is not None or time.perf_counter() - t > 30: raise SystemExit(f"{programa} no arrancó")
            time.sleep(0.002)

def carga(esc, segundos, o):
    r = subprocess.run(["taskset", "-c", o.nucleos_carga, "wrk", f"-t{len(o.nucleos_carga.split(','))}", f"-c{o.clientes}", f"-d{segundos}s",
        "--latency", "--timeout", "10s", "-s", f"{AQUI}/carga.lua", f"http://127.0.0.1:{PUERTO}"], env={**os.environ, "ESCENARIO": esc}, capture_output=True, text=True)
    return json.loads(r.stdout.split("JSON ", 1)[1])

def main():
    a = argparse.ArgumentParser(description=__doc__)
    a.add_argument("programas", nargs="*", default=[f"{AQUI}/../target/release/tienda-rust"])
    a.add_argument("--escenarios", default="salud,uno,lista,pagina,pedido"); a.add_argument("--rondas", type=int, default=3)
    a.add_argument("--segundos", type=int, default=5); a.add_argument("--calentar", type=int, default=2)
    a.add_argument("--clientes", type=int, default=64); a.add_argument("--conexiones", type=int, default=16)
    a.add_argument("--nucleos", default="0", help="the processors of the shop"); a.add_argument("--nucleos_carga", default="3")
    a.add_argument("--salida", help="a file that gets a JSON line for each run")
    o = a.parse_args()
    try: base = int(open(sql("SHOW data_directory") + "/postmaster.pid").readline())
    except (OSError, ValueError): base = 0  # PostgreSQL is on another machine, or its files are not ours to read.
    todo = collections.defaultdict(list)
    for ronda in range(o.rondas):
        for programa in o.programas if ronda % 2 == 0 else o.programas[::-1]:
            p, arranque = arrancar(programa, o)
            try:
                for esc in o.escenarios.split(","):
                    if esc == "pedido": sql("TRUNCATE pedidos, stroma_jobs"); sql("CHECKPOINT")
                    if o.calentar: carga(esc, o.calentar, o)
                    antes = cpu(p.pid), cpu(base)
                    r = carga(esc, o.segundos, o)
                    seg, usado = r["us"] / 1e6, (cpu(p.pid) - antes[0], cpu(base) - antes[1])
                    mb = sum(int(l.split()[1]) for l in open(f"/proc/{p.pid}/smaps_rollup") if l.startswith("Pss:")) / 1024
                    fila = dict(programa=os.path.basename(programa), escenario=esc, ronda=ronda, clientes=o.clientes, conexiones=o.conexiones, nucleos=o.nucleos,
                        rps=round((r["n"] - r["malas"]) / seg), p50=r["p50"], p99=r["p99"], malas=r["malas"], cpu_us=round(usado[0] / max(r["n"], 1) * 1e6, 1),
                        cpu_app=round(usado[0] / seg, 2), cpu_pg=round(usado[1] / seg, 2), mb=round(mb, 1), arranque_ms=round(arranque))
                    todo[esc, fila["programa"]].append(fila)
                    if o.salida: open(o.salida, "a").write(json.dumps(fila) + "\n")
            finally:
                p.terminate(); p.wait()
    print(f"{'':26} {'por seg.':>9} {'p50 ms':>8} {'p99 ms':>8} {'us/pet.':>8} {'cpu':>5} {'cpu pg':>6} {'MB':>6} {'malas':>6}")
    for (esc, programa), filas in sorted(todo.items(), key=lambda x: o.escenarios.find(x[0][0])):
        m = lambda c: statistics.median(f[c] for f in filas)
        print(f"{esc:8} {programa:17} {m('rps'):9.0f} {m('p50'):8.2f} {m('p99'):8.2f} {m('cpu_us'):8.1f} {m('cpu_app'):5.2f} {m('cpu_pg'):6.2f} {m('mb'):6.1f} {sum(f['malas'] for f in filas):6}")

main()
