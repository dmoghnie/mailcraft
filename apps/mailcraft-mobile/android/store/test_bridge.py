"""Verify packaged MCP boundary with synthetic, session-scoped values."""
import json
import subprocess
import sys
import uuid

import argparse
parser = argparse.ArgumentParser(description="Exercise an enabled agent store in a dedicated debuggable MailCraft test installation. Use a disposable clone with an applicationIdSuffix.")
parser.add_argument("--serial", required=True)
parser.add_argument("--package", required=True)
parser.add_argument("--large-vectors", action="store_true", help="Exercise lazy indexing with 521 synthetic 32-dimensional memories.")
args = parser.parse_args()
if not args.package.startswith("io.github.zidan44.MailCraft.") or not args.package.replace(".", "").isalnum():
    parser.error("Supply a disposable test application ID with a suffix")
adb = ["adb", "-s", args.serial, "shell", "-T"]
base = subprocess.check_output(adb+["pm","path",args.package], text=True).strip().splitlines()[0].removeprefix("package:").removesuffix("/base.apk")
abi = subprocess.check_output(adb+["getprop","ro.product.cpu.abi"],text=True).strip()
lib = {"arm64-v8a":"arm64","x86_64":"x86_64"}.get(abi)
if lib is None: parser.error("Unsupported test ABI")
exe = base + "/lib/" + lib + "/libmailcraft_agent_store.so"
adb += ["run-as", args.package]
root = subprocess.check_output(adb+["pwd"],text=True).strip()+"/no_backup/agent-store-pg17"
seq = 0
def start():
    return subprocess.Popen(adb+[exe,root],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
def ask(child, method, params):
    global seq
    seq+=1
    child.stdin.write(json.dumps({"jsonrpc":"2.0","id":seq,"method":method,"params":params})+"\n")
    child.stdin.flush()
    result=json.loads(child.stdout.readline())
    assert result["id"]==seq, result.get("id")
    return result["result"]
def call(child,name,args,error=False):
    res=ask(child,"tools/call",{"name":name,"arguments":args})
    if error:
        assert res.get("isError"), name
        return
    assert not res.get("isError"), (name,res.get("content"))
    return json.loads(res["content"][0]["text"])
def finish(child):
    child.stdin.close()
    if child.wait(timeout=15): raise RuntimeError("unclean close")
def session(child):
    return call(child,"start_session",{"agent":"fixture","run":str(uuid.uuid4())})
child=start()
assert ask(child,"initialize",{})["serverInfo"]["name"]=="mailcraft-agent-store"
assert {t["name"] for t in ask(child,"tools/list",{})["tools"]} >= {"start_session","read_scratch","write_scratch","remember","nearest","events"}
a=session(child); b=session(child)
assert call(child,"write_scratch",{**a,"name":"test","value":"42"})["saved"]
assert call(child,"read_scratch",{**a,"name":"test"})["value"]=="42"
call(child,"read_scratch",{**a,"credential":b["credential"],"name":"test"},True)
for body,emb in [("far",[0,1]),("near",[1,0])]:
    assert call(child,"remember",{**a,"body":body,"model":"fixture","embedding":emb})["id"]>0
assert call(child,"nearest",{**a,"model":"fixture","embedding":[1,0],"limit":2})["memories"][0][1]=="near"
assert call(child,"nearest",{**b,"model":"fixture","embedding":[1,0],"limit":2})["memories"]==[]
assert len(call(child,"events",{**a,"after":0,"limit":10})["events"])>=3
finish(child)
child=start()
c=session(child)
conversation=call(child,"create_conversation",{**a,"recipients":[b["session"],c["session"]]})["conversation"]
message={"conversation":conversation,"request":"one","body":"synthetic team message"}
sent=call(child,"send_message",{**a,**message})["message"]
assert call(child,"send_message",{**a,**message})["message"]==sent
assert call(child,"read_messages",{**b,"conversation":conversation,"after":0,"limit":5})["messages"][0]["body"]==message["body"]
assert call(child,"conversations",{**c,"after":0,"limit":5})["conversations"][0][0]==conversation
call(child,"read_messages",{**session(child),"conversation":conversation,"after":0,"limit":5},True)
assert call(child,"read_scratch",{**a,"name":"test"})["value"]=="42"
finish(child)
print("PASS initialize, tools/list, session, scratch, credential isolation, vector ranking, isolated memory, event cursor, group membership, message replay/deduplication, nonmember rejection, clean shutdown, cold reopen")

if args.large_vectors:
    child = start()
    principal, other = session(child), session(child)
    flat = [1] * 32
    target = [1] + [0] * 31
    model = "synthetic-32"

    def remember(scope, vector, body, group=model):
        result = call(child, "remember", {**scope, "model": group, "embedding": vector, "body": body})
        assert result["id"] > 0

    def nearest(scope, vector, limit):
        result = call(child, "nearest", {**scope, "model": model, "embedding": vector, "limit": limit})
        return [row[1] for row in result["memories"]]

    remember(principal, [1, 0], "two dimensions")
    remember(other, target, "private")
    remember(principal, target, "other model", "another model")
    for n in range(520):
        remember(principal, flat, f"tie-{n}")
    remember(principal, target, "unique target")
    finish(child)
    child = start()
    assert nearest(principal, target, 20)[0] == "unique target"
    assert nearest(principal, target, 1) == ["unique target"]
    assert nearest(principal, flat, 8) == [f"tie-{n}" for n in range(8)]
    assert nearest(principal, [1, 0], 8) == ["two dimensions"]
    assert nearest(other, target, 8) == ["private"]
    call(child, "nearest", {**principal, "credential": other["credential"], "model": model, "embedding": target, "limit": 8}, True)
    finish(child)
    child = start()
    assert nearest(principal, target, 1) == ["unique target"]
    finish(child)
    print("PASS large-vector search, exact tie ordering, mixed dimensions, scoped reads, cold reopen")
