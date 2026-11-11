"""Capture the Stream Dock app's WinUSB traffic.

The official app does not go through hidapi's ReadFile path: it opens the
device with WinUSB and uses WinUsb_ReadPipe / WinUsb_WritePipe. That is why
earlier hooks saw completed reads with no payload, and why the HID handle our
driver opens never receives key reports.

Usage:
    python winusb_hook.py <pid> <out.jsonl>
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
var winusb = Process.getModuleByName('WINUSB.DLL');

function grab(ptr, len, cap) {
  try {
    var n = Math.min(len, cap || 32);
    return Array.from(new Uint8Array(ptr.readByteArray(n)));
  } catch (e) { return []; }
}

function send(kind, payload) { send(Object.assign({ kind: kind }, payload)); }

// WinUsb_ReadPipe(hInterface, pipeId, buffer, bufferLength, bytesRead, overlapped)
var read = winusb.getExportByName('WinUsb_ReadPipe');
Interceptor.attach(read, {
  onEnter: function (args) {
    this.buf = args[2];
    this.len = args[3].toInt32();
    this.pipe = args[1].toInt32();
  },
  onLeave: function () {
    // Synchronous call: buffer is filled when the function returns.
    var bytes = grab(this.buf, this.len, 32);
    var nz = false;
    for (var i = 0; i < bytes.length; i++) if (bytes[i] !== 0) { nz = true; break; }
    if (nz) send('read', { pipe: this.pipe, len: bytes.length, bytes: bytes });
  }
});

// WinUsb_WritePipe(hInterface, pipeId, buffer, bufferLength, bytesWritten, overlapped)
var write = winusb.getExportByName('WinUsb_WritePipe');
Interceptor.attach(write, {
  onEnter: function (args) {
    var bytes = grab(args[2], args[3].toInt32(), 24);
    if (bytes.length >= 4) send('write', { pipe: args[1].toInt32(), bytes: bytes });
  }
});

// WinUsb_GetOverlappedResult(hInterface, lpOverlapped, lpNumberOfBytesTransferred, bWait)
var gor = winusb.getExportByName('WinUsb_GetOverlappedResult');
Interceptor.attach(gor, {
  onEnter: function (args) { this.ptr = args[2]; this.ok = false; },
  onLeave: function (ret) { this.ok = ret.toInt32() !== 0; if (this.ok) send('ovl', { n: this.ptr.readUInt32() }); }
});

send('note', { msg: 'winusb hooked' });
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
