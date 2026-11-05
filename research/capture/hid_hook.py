"""Attach to the running Stream Dock app and log HID reports.

Only reports that look like the vendor protocol are written. Image chunks are
counted, not dumped.
"""
from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import frida

OUT = Path(r"F:\StreamDock-Studio\research\capture\hid.jsonl")
PID = None
for arg in sys.argv[1:]:
    if arg.endswith(".jsonl"):
        OUT = Path(arg)
    elif arg.isdigit():
        PID = int(arg)

JS = r"""
function preview(ptr, len, cap) {
  var n = Math.min(len, cap || 32);
  if (n <= 0) return [];
  try {
    return Array.from(new Uint8Array(ptr.readByteArray(n)));
  } catch (e) {
    return [];
  }
}

function hasMark(bytes) {
  for (var i = 0; i + 2 < bytes.length; i++) {
    if (bytes[i] === 0x48 && bytes[i + 1] === 0x53 && bytes[i + 2] === 0x56) return true;
  }
  for (var j = 0; j + 5 < bytes.length; j++) {
    if (bytes[j] === 0x48 && bytes[j + 1] === 0x00 && bytes[j + 2] === 0x53 &&
        bytes[j + 3] === 0x00 && bytes[j + 4] === 0x56 && bytes[j + 5] === 0x00) return true;
  }
  return false;
}

function isVendor(bytes, len) {
  if (len === 1025 || len === 513 || len === 1024 || len === 512) return true;
  if (bytes.length >= 4 && bytes[0] === 0x00 && bytes[1] === 0x43 && bytes[2] === 0x52 && bytes[3] === 0x54) return true;
  if (bytes.length >= 3 && bytes[0] === 0x43 && bytes[1] === 0x52 && bytes[2] === 0x54) return true;
  if (bytes.length >= 3 && bytes[0] === 0x41 && bytes[1] === 0x43 && bytes[2] === 0x4b) return true;
  return false;
}

function interesting(bytes) {
  if (bytes.length >= 4 && bytes[1] === 0x43 && bytes[2] === 0x52 && bytes[3] === 0x54) return true;
  if (bytes.length >= 3 && bytes[0] === 0x43 && bytes[1] === 0x52 && bytes[2] === 0x54) return true;
  if (bytes.length >= 3 && bytes[0] === 0x41 && bytes[1] === 0x43 && bytes[2] === 0x4b) return true;
  return false;
}

var chunkCount = 0;

function emit(kind, api, len, bytes) {
  if (interesting(bytes) || len < 64) {
    send({ kind: kind, api: api, len: len, bytes: bytes, chunksSince: chunkCount });
    chunkCount = 0;
    return;
  }
  chunkCount += 1;
  if (chunkCount === 1 || chunkCount % 20 === 0) {
    send({ kind: 'chunk', api: api, len: len, n: chunkCount, head: bytes.slice(0, 8) });
  }
}

function exportAddr(moduleName, exportName) {
  var mod = Process.findModuleByName(moduleName);
  if (mod === null) return null;
  return mod.findExportByName(exportName);
}

var seenWrite = 0;
var seenNt = 0;
var seenIoctl = 0;

function hookNtWrite() {
  var addr = exportAddr('ntdll.dll', 'NtWriteFile');
  if (addr === null) {
    send({ kind: 'note', api: 'NtWriteFile', msg: 'missing' });
    return;
  }
  Interceptor.attach(addr, {
    onEnter: function (args) {
      try {
        var len = args[6].toInt32();
        if (len < 64 || len > 4096) return;
        seenNt += 1;
        if (seenNt > 30 && !isVendor(preview(args[5], len), len)) return;
        var bytes = preview(args[5], len);
        if (seenNt <= 8 || isVendor(bytes, len)) emit('nt', 'NtWriteFile', len, bytes);
      } catch (e) {
        if (seenNt < 3) send({ kind: 'note', api: 'NtWriteFile', msg: String(e) });
      }
    }
  });
  send({ kind: 'note', api: 'NtWriteFile', msg: 'hooked' });
}

function hookIoctl() {
  var addr = exportAddr('kernel32.dll', 'DeviceIoControl');
  if (addr === null) {
    send({ kind: 'note', api: 'DeviceIoControl', msg: 'missing' });
    return;
  }
  Interceptor.attach(addr, {
    onEnter: function (args) {
      this.skip = true;
      try {
        var code = args[1].toUInt32();
        if ((code >>> 16) !== 0x0b) return;
        this.skip = false;
        this.code = code;
        this.out = args[4];
        this.outLen = args[5].toInt32();
        seenIoctl += 1;
        var n = args[3].toInt32();
        var bytes = n > 0 ? preview(args[2], n, 64) : [];
        if (isVendor(bytes, n) || hasMark(bytes)) {
          send({ kind: 'ioctl', api: 'DeviceIoControl', code: code, len: n, bytes: bytes });
        }
      } catch (e) {
        if (seenIoctl < 3) send({ kind: 'note', api: 'DeviceIoControl', msg: String(e) });
      }
    },
    onLeave: function () {
      if (this.skip || this.outLen <= 0) return;
      var bytes = preview(this.out, this.outLen, Math.min(this.outLen, 256));
      if (isVendor(bytes, this.outLen) || hasMark(bytes)) {
        send({ kind: 'ioctl-out', api: 'DeviceIoControl', code: this.code, len: this.outLen, bytes: bytes });
      }
    }
  });
  send({ kind: 'note', api: 'DeviceIoControl', msg: 'hooked' });
}

function hookBuf(moduleName, exportName, kind, bufIndex, lenIndex, readOnLeave, always) {
  var addr = exportAddr(moduleName, exportName);
  if (addr === null) {
    send({ kind: 'note', api: exportName, msg: 'missing' });
    return;
  }
  Interceptor.attach(addr, {
    onEnter: function (args) {
      this.buf = args[bufIndex];
      this.len = args[lenIndex].toInt32();
      if (!readOnLeave) {
        var bytes = preview(this.buf, this.len, 48);
        if (isVendor(bytes, this.len) || hasMark(bytes)) emit(kind, exportName, this.len, bytes);
      }
    },
    onLeave: function (ret) {
      if (!readOnLeave) return;
      var cap = (this.len >= 128) ? Math.min(this.len, 512) : Math.min(this.len, 128);
      var bytes = preview(this.buf, this.len, cap);
      if (always || isVendor(bytes, this.len) || hasMark(bytes)) {
        send({ kind: kind, api: exportName, len: this.len, ret: ret.toInt32(), bytes: bytes });
      }
    }
  });
  send({ kind: 'note', api: exportName, msg: 'hooked' });
}

hookBuf('kernel32.dll', 'WriteFile', 'out', 1, 2, false, false);
hookBuf('kernelbase.dll', 'WriteFile', 'out', 1, 2, false, false);
hookBuf('kernel32.dll', 'ReadFile', 'in', 1, 2, true, false);
hookBuf('kernelbase.dll', 'ReadFile', 'in', 1, 2, true, false);
hookNtWrite();
hookIoctl();

var hidHooked = false;
function hookHid() {
  if (hidHooked) return;
  if (exportAddr('hid.dll', 'HidD_GetFeature') === null) return;
  hidHooked = true;
  hookBuf('hid.dll', 'HidD_SetOutputReport', 'out', 1, 2, false, false);
  hookBuf('hid.dll', 'HidD_SetFeature', 'out', 1, 2, false, false);
  hookBuf('hid.dll', 'HidD_GetFeature', 'in', 1, 2, true, true);
  hookBuf('hid.dll', 'HidD_GetInputReport', 'in', 1, 2, true, true);
  hookBuf('hid.dll', 'HidD_GetIndexedString', 'in', 2, 3, true, true);
  hookBuf('hid.dll', 'HidD_GetManufacturerString', 'in', 1, 2, true, true);
  hookBuf('hid.dll', 'HidD_GetProductString', 'in', 1, 2, true, true);
  hookBuf('hid.dll', 'HidD_GetSerialNumberString', 'in', 1, 2, true, true);
}
var hidTries = 0;
function waitHid() {
  hookHid();
  hidTries += 1;
  if (!hidHooked && hidTries < 40) setTimeout(waitHid, 250);
}
waitHid();
"""


def main() -> None:
    OUT.parent.mkdir(parents=True, exist_ok=True)
    spawned = None
    if PID:
        session = frida.attach(PID)
    else:
        spawned = frida.spawn([r"C:\Program Files (x86)\StreamDock\StreamDock.exe"])
        session = frida.attach(spawned)
    script = session.create_script(JS)
    log = OUT.open("a", encoding="utf-8")

    def on_message(message, _data) -> None:
        payload = message.get("payload", message)
        line = json.dumps({"t": time.time(), "msg": payload}, ensure_ascii=False)
        log.write(line + "\n")
        log.flush()
        if isinstance(payload, dict) and payload.get("kind") != "chunk":
            print(line, flush=True)

    script.on("message", on_message)
    script.load()
    if spawned is not None:
        frida.resume(spawned)
        print(f"spawned {spawned}", flush=True)
    else:
        print(f"attached {PID}", flush=True)
    print(f"logging {OUT}", flush=True)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        session.detach()


if __name__ == "__main__":
    main()
