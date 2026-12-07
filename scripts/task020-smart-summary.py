import json, sys
j = json.load(open(sys.argv[1]))
for r in j["rows"]:
    print("==", r["scenario"], r["ranges_ms"])
    print("  smart rc", r["smart_rc"], "total s", r["smart_total_s"], "bytes", r.get("smart_bytes"), "| exact-save s", r.get("exact_save_s"), "bytes", r.get("exact_save_bytes"), "rc", r.get("exact_save_rc"))
    v = r.get("verify")
    if v: print("  verify", v["overall"], [c["status"] for c in v["checks"]], "verify_s", r["verify_s"])
    sr = r.get("smart_report")
    if sr: print("  copied", sr["frames_copied"], "encoded", sr["frames_encoded"], "stages", sr["stages_s"], "sps diff", sr["sps_differences"])
    print("  mf joins", r.get("mf_seek_through_joins"))
    if "smart_error" in r: print("  ERR", r["smart_error"][-300:])
