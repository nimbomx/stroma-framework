#!/usr/bin/env python3
"""Measures the shop, or several programs taking turns: medir.py [PROGRAM...] [--escenarios uno,lista] [--rondas 3]

BASE_URL is the database, already loaded with datos.sql. REDIS_URL is where Nest keeps its jobs: a Redis only for this, because it is emptied.
It needs wrk, taskset and psql. --leer FILE... shows the medians of what was already measured.
"""
import argparse, collections, json, os, signal, statistics, subprocess, time, urllib.request

AQUI = os.path.dirname(os.path.abspath(__file__))
TICK = os.sysconf("SC_CLK_TCK")
PUERTO = "8100"
ORDEN = "salud,uno,lista,pagina,pedido,espera,entrar"
abrir = urllib.request.build_opener(urllib.request.ProxyHandler({})).open

def sql(texto):
    return subprocess.run(["psql", "-qAt", os.environ["BASE_URL"], "-c", texto], capture_output=True, text=True).stdout.strip()

def hijos(raiz):
    """A process and the ones it started."""
    todos = [raiz]
    for p in filter(str.isdigit, os.listdir("/proc")):
        try: padre = int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[1])
        except OSError: continue
        if padre == raiz: todos.append(int(p))
    return todos

def memoria(raiz):
    return sum(int(l.split()[1]) for p in hijos(raiz) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith("Pss:")) / 1024

def cpu(raiz):
    """Seconds of processor used by a process and its children, the finished ones included."""
    total = 0
    for p in hijos(raiz):
        try: c = open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()
        except OSError: continue
        total += sum(map(int, c[11:15]))
    return total / TICK

def arrancar(programa, o):
    t = time.perf_counter()
    entorno = {**os.environ, "PUERTO": PUERTO, "CONEXIONES": str(o.conexiones), "RUST_LOG": "warn"}
    p = subprocess.Popen(["taskset", "-c", o.nucleos, programa], env=entorno, start_new_session=True)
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

def parar(p):
    """Every process of the program, because the next one needs the port."""
    os.killpg(p.pid, signal.SIGTERM)
    p.wait()
    for _ in range(100):
        try: os.killpg(p.pid, 0)
        except ProcessLookupError: return
        time.sleep(0.1)
    os.killpg(p.pid, signal.SIGKILL)

def limpiar():
    """Orders and jobs pile up while nobody works on them, and the next program would pay for it."""
    sql("TRUNCATE " + sql("SELECT string_agg(tablename, ', ') FROM pg_tables WHERE schemaname = 'public' AND tablename IN ('pedidos', 'stroma_jobs', 'jobs')"))
    sql("CHECKPOINT")
    if u := os.environ.get("REDIS_URL"): subprocess.run(["redis-cli", "-u", u, "flushdb"], capture_output=True)

def main():
    a = argparse.ArgumentParser(description=__doc__)
    a.add_argument("programas", nargs="*", default=[f"{AQUI}/../target/release/tienda-rust"])
    a.add_argument("--escenarios", default="salud,uno,lista,pagina,pedido"); a.add_argument("--rondas", type=int, default=3)
    a.add_argument("--segundos", type=int, default=5); a.add_argument("--calentar", type=int, default=2)
    a.add_argument("--clientes", type=int, default=64); a.add_argument("--conexiones", type=int, default=16)
    a.add_argument("--nucleos", default="0", help="the processors of the shop"); a.add_argument("--nucleos_carga", default="3", help="the processors of wrk")
    a.add_argument("--leer", nargs="+", help="files of --salida: shows them and measures nothing")
    a.add_argument("--salida", help="a file that gets a JSON line for each run")
    o = a.parse_args()
    todo = collections.defaultdict(list)
    if o.leer:
        for fila in (json.loads(l) for f in o.leer for l in open(f)): todo[fila["escenario"], fila["programa"]].append(fila)
        return mostrar(todo)
    try: base = int(open(sql("SHOW data_directory") + "/postmaster.pid").readline())
    except (OSError, ValueError): base = 0  # PostgreSQL is on another machine, or its files are not ours to read.
    for ronda in range(o.rondas):
        for programa in o.programas[ronda % len(o.programas):] + o.programas[:ronda % len(o.programas)]:
            p, arranque = arrancar(programa, o)
            try:
                for esc in o.escenarios.split(","):
                    if esc == "pedido": limpiar()
                    if o.calentar: carga(esc, o.calentar, o)
                    antes = cpu(p.pid), cpu(base)
                    r = carga(esc, o.segundos, o)
                    seg, usado = r["us"] / 1e6, (cpu(p.pid) - antes[0], cpu(base) - antes[1])
                    fila = dict(programa=os.path.basename(programa), escenario=esc, ronda=ronda, clientes=o.clientes, conexiones=o.conexiones, nucleos=o.nucleos,
                        rps=round((r["n"] - r["malas"]) / seg), p50=r["p50"], p99=r["p99"], malas=r["malas"], cpu_us=round(usado[0] / max(r["n"], 1) * 1e6, 1),
                        cpu_app=round(usado[0] / seg, 2), cpu_pg=round(usado[1] / seg, 2), mb=round(memoria(p.pid), 1), arranque_ms=round(arranque))
                    todo[esc, fila["programa"]].append(fila)
                    if o.salida: open(o.salida, "a").write(json.dumps(fila) + "\n")
            finally:
                parar(p)
    mostrar(todo)

def mostrar(todo):
    print(f"{'':26} {'por seg.':>9} {'p50 ms':>8} {'p99 ms':>8} {'us/pet.':>8} {'cpu':>5} {'cpu pg':>6} {'MB':>6} {'malas':>6}")
    for (esc, programa), filas in sorted(todo.items(), key=lambda x: (ORDEN.find(x[0][0]), x[0][1])):
        m = lambda c: statistics.median(f[c] for f in filas)
        print(f"{esc:8} {programa:17} {m('rps'):9.0f} {m('p50'):8.2f} {m('p99'):8.2f} {m('cpu_us'):8.1f} {m('cpu_app'):5.2f} {m('cpu_pg'):6.2f} {m('mb'):6.1f} {sum(f['malas'] for f in filas):6}")

main()
