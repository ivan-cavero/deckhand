"""Attach to the running Stream Dock app and capture *completed* HID reads.

The earlier hook sampled ReadFile's buffer on entry, which is empty for
overlapped I/O: the data arrives later, when the operation completes and
GetOverlappedResult fills the buffer. This hook correlates the two calls:
ReadFile entry remembers (overlapped pointer -> buffer pointer), and
GetOverlappedResult exit reads the buffer the kernel just filled.

Usage:
    python input_hook.py <pid> <out.jsonl>
"""
from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import frida

PID = int(sys.argv[1])
OUT = Path(sys.argv[2])

JS = r"""
var pending = new Map();   // overlapped ptr string -> { buf: ptr, len: int }
var stats = { readfile: 0, completed: 0, emitted: 0 };

function grabBytes(ptr, len, cap) {
  try {
    var n = Math.min(len, cap || 32);
    return Array.from(new Uint8Array(ptr.readByteArray(n)));
  } catch (e) { return []; }
}

var rf = Process.getModuleByName('kernel32.dll').getExportByName('ReadFile');
var g = Process.getModuleByName('kernel32.dll').getExportByName('GetOverlappedResult');

if (rf === null) {
  send({ kind: 'note', api: 'ReadFile', msg: 'missing' });
} else {
  Interceptor.attach(rf, {
    onEnter: function (args) {
      // ReadFile(hFile, lpBuffer, nBytes, lpNumberOfBytesRead, lpOverlapped)
      var overlapped = args[4];
      if (overlapped.isNull()) return;
      pending.set(overlapped.toString(), {
        buf: args[1],
        len: args[2].toInt32()
      });
      stats.readfile += 1;
    }
  });
  send({ kind: 'note', api: 'ReadFile', msg: 'hooked' });
}

if (g === null) {
  send({ kind: 'note', api: 'GetOverlappedResult', msg: 'missing' });
} else {
  Interceptor.attach(g, {
    onEnter: function (args) {
      this.overlapped = args[1];
      this.transferred = args[2];
    },
    onLeave: function (ret) {
      if (ret.toInt32() === 0) return;
      stats.completed += 1;
      try {
        var key = this.overlapped.toString();
        var entry = pending.get(key);
        if (entry === undefined) return;
        var n = this.transferred.readUInt32();
        if (n < 8 || n > 4096) return;
        var bytes = grabBytes(entry.buf, n, 32);
        if (bytes.length === 0) return;
        var nonzero = false;
        for (var i = 0; i < bytes.length; i++) { if (bytes[i] !== 0) { nonzero = true; break; } }
        if (!nonzero) return;
        stats.emitted += 1;
        send({ kind: 'completed-read', api: 'GetOverlappedResult',
               transferred: n, bytes: bytes, stats: stats });
      } catch (e) {
        send({ kind: 'note', api: 'GetOverlappedResult', msg: String(e) });
      }
    }
  });
  send({ kind: 'note', api: 'GetOverlappedResult', msg: 'hooked' });
}

// Some builds wait with WaitForSingleObject then call ReadFile synchronously.
// Keep a periodic stats pulse so the operator can see the hooks are alive.
setInterval(function () { send({ kind: 'stats', stats: stats }); }, 5000);
"""


def main() -> None:
    OUT.parent.mkdir(parents=True, exist_ok=True)
    session = frida.attach(PID)
    script = session.create_script(JS)
    log = OUT.open("a", encoding="utf-8")

    def on_message(message, _data) -> None:
        payload = message.get("payload", message)
        log.write(json.dumps({"t": time.time(), "msg": payload}, ensure_ascii=False) + "\n")
        log.flush()
        if payload.get("kind") != "stats":
            print(json.dumps(payload), flush=True)

    script.on("message", on_message)
    script.load()
    print(f"attached {PID}, logging {OUT}", flush=True)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        session.detach()


if __name__ == "__main__":
    main()
