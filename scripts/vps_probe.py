import glob, json, os, sqlite3, subprocess, time

cfg = json.loads(bytes.fromhex("__CFG_HEX__").decode("utf-8"))

def fmt_age(ts):
    if not ts:
        return ""
    diff = max(0, int(time.time() - ts))
    if diff < 60:
        return f"{diff}s ago"
    if diff < 3600:
        return f"{diff // 60}m ago"
    if diff < 86400:
        return f"{diff // 3600}h ago"
    return f"{diff // 86400}d ago"

def run_cmd(args):
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=4)
        return p.returncode, p.stdout.strip(), p.stderr.strip()
    except Exception as e:
        return 1, "", str(e)

def read_recent_rows(cur, table, cols):
    out = []
    try:
        rows = cur.execute(f'SELECT * FROM "{table}" ORDER BY rowid DESC LIMIT 5').fetchall()
        for r in rows:
            parts = []
            for cname, val in zip(cols, r):
                if val is None or val == "":
                    continue
                s = str(val).replace("\n", " ").strip()
                if len(s) > 36:
                    s = s[:33] + "..."
                parts.append(f"{cname}={s}")
                if len(parts) >= 6:
                    break
            if parts:
                out.append(", ".join(parts))
    except Exception:
        pass
    return out

def probe_trackerpro():
    svc = cfg.get("trackerpro_service") or "trackerbot.service"
    tdir = os.path.expanduser(cfg.get("trackerpro_dir") or "~/TrackerBot")
    tdb = os.path.expanduser(cfg.get("trackerpro_db") or "")
    rc, out, _ = run_cmd(["systemctl", "is-active", svc])
    svc_state = out.splitlines()[0].strip() if out else "unknown"
    active = (rc == 0 and svc_state == "active")
    if not active:
        rc2, pg, _ = run_cmd(["pgrep", "-f", "tracker"])
        if rc2 == 0 and pg:
            active = True
            svc_state = "running"

    err_line = ""
    _, jout, _ = run_cmd(["journalctl", "-u", svc, "-n", "25", "--no-pager", "--output=short"])
    jlines = [l.strip() for l in jout.splitlines() if l.strip()]
    recent_logs = [l[-150:] for l in jlines[-8:]]
    for line in reversed(jlines):
        low = line.lower()
        if any(k in low for k in ("error", "traceback", "exception", "429", "failed", "zenrows", "unreachable")):
            err_line = line[-90:]
            break

    db_path = tdb if (tdb and os.path.isfile(tdb)) else ""
    if not db_path:
        for cand_dir in (tdir, os.path.expanduser("~/trackerbot"), os.path.expanduser("~/TrackerPro")):
            if os.path.isdir(cand_dir):
                for pat in ("*.db", "*.sqlite", "*.sqlite3"):
                    matches = [m for m in glob.glob(os.path.join(cand_dir, pat)) if os.path.isfile(m)]
                    if matches:
                        db_path = matches[0]
                        break
            if db_path:
                break

    item_count, last_seen, recent_rows = None, "", []
    if db_path and os.path.isfile(db_path):
        last_seen = fmt_age(os.path.getmtime(db_path))
        try:
            conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True, timeout=2.0)
            cur = conn.cursor()
            tables = [r[0] for r in cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchall()]
            target = next((t for t in tables if any(k in t.lower() for k in ("track", "item", "product", "price", "watch"))), tables[0] if tables else None)
            if target:
                cols = [r[1] for r in cur.execute(f'PRAGMA table_info("{target}")').fetchall()]
                item_count = cur.execute(f'SELECT COUNT(*) FROM "{target}"').fetchone()[0]
                recent_rows = read_recent_rows(cur, target, cols)
            conn.close()
        except Exception as e:
            if not err_line:
                err_line = f"DB read: {str(e)[:60]}"

    return {
        "active": active,
        "service_state": svc_state,
        "item_count": item_count,
        "last_seen": last_seen,
        "error": err_line,
        "recent_rows": recent_rows,
        "recent_logs": recent_logs,
    }

def probe_kalshi():
    kdir = os.path.expanduser(cfg.get("kalshi_dir") or "~/kalshi-ai-bot")
    kdb = os.path.expanduser(cfg.get("kalshi_db") or os.path.join(kdir, "kalshi_live_journal.db"))
    klog = os.path.expanduser(cfg.get("kalshi_log") or os.path.join(kdir, "trader.log"))

    rc, out, _ = run_cmd(["systemctl", "is-active", "kalshi-stats.service"])
    svc_active = (rc == 0 and out.strip() == "active")
    log_age_secs, last_seen = None, ""
    if os.path.isfile(klog):
        mtime = os.path.getmtime(klog)
        log_age_secs, last_seen = int(time.time() - mtime), fmt_age(mtime)
    elif os.path.isfile(kdb):
        mtime = os.path.getmtime(kdb)
        log_age_secs, last_seen = int(time.time() - mtime), fmt_age(mtime)

    active = svc_active or (log_age_secs is not None and log_age_secs < 7200)

    err_line, recent_logs = "", []
    if os.path.isfile(klog):
        try:
            with open(klog, "r", encoding="utf-8", errors="ignore") as f:
                tail = [l.strip() for l in f.readlines()[-50:] if l.strip()]
            recent_logs = [l[-150:] for l in tail[-8:]]
            for line in reversed(tail):
                low = line.lower()
                if any(k in low for k in ("429", "410", "error", "traceback", "exception", "stale")):
                    err_line = line[-90:]
                    break
        except Exception:
            pass

    total_trades, v2_trades, recent_rows = None, None, []
    if os.path.isfile(kdb):
        try:
            conn = sqlite3.connect(f"file:{kdb}?mode=ro", uri=True, timeout=2.0)
            cur = conn.cursor()
            tables = [r[0] for r in cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchall()]
            target = next((t for t in tables if any(k in t.lower() for k in ("trade", "journal", "bet", "order"))), tables[0] if tables else None)
            if target:
                cols = [r[1] for r in cur.execute(f'PRAGMA table_info("{target}")').fetchall()]
                total_trades = cur.execute(f'SELECT COUNT(*) FROM "{target}"').fetchone()[0]
                if "strategy_v" in cols:
                    v2_trades = cur.execute(f'SELECT COUNT(*) FROM "{target}" WHERE strategy_v = ?', ("v2",)).fetchone()[0]
                recent_rows = read_recent_rows(cur, target, cols)
            conn.close()
        except Exception as e:
            if not err_line:
                err_line = f"DB read: {str(e)[:60]}"

    return {
        "active": active,
        "total_trades": total_trades,
        "v2_trades": v2_trades,
        "last_seen": last_seen,
        "error": err_line,
        "recent_rows": recent_rows,
        "recent_logs": recent_logs,
    }

print(json.dumps({"trackerpro": probe_trackerpro(), "kalshi": probe_kalshi()}))
