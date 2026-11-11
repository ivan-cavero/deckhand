"""Full-fidelity capture of the Stream Dock app doing a boot-logo change.

Unlike `hid_hook.py`, this logs every output report in full instead of a 32-byte
preview and a chunk counter, because the point is to see the logo body byte for
byte. It also hooks the WinUSB pipe exports, so a bulk transfer would be visible
if the app uses one.

Usage:
    python logo_capture.py <pid> <out.jsonl> [seconds]
"""
from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import frida

JS = r"""
// No local `send` binding: frida provides a global one and redeclaring it throws.
function hexOf(ptr, len, cap) {
  var n = Math.min(len, cap);
  if (n <= 0) return [];
  try {
    return Array.from(new Uint8Array(ptr.readByteArray(n)));
  } catch (e) {
    return [];
  }
}

function emit(kind, api, len, bytes, extra) {
  var msg = { kind: kind, api: api, len: len, bytes: bytes };
  if (extra) { for (var k in extra) msg[k] = extra[k]; }
  send(msg);
}

function attachWrite(moduleName, exportName) {
  var mod = Process.findModuleByName(moduleName);
  if (mod === null) return false;
  var addr = mod.findExportByName(exportName);
  if (addr === null) return false;
  Interceptor.attach(addr, {
    onEnter: function (args) {
      try {
        var len = args[2].toInt32();
        if (len <= 0 || len > 65536) return;
        // Full report, not a preview: 1025-byte packets are the ones that matter.
        emit('out', exportName, len, hexOf(args[1], len, 4096));
      } catch (e) {
        send({ kind: 'note', api: exportName, msg: String(e) });
      }
    }
  });
  send({ kind: 'note', api: exportName, msg: 'hooked' });
  return true;
}

function attachNtWrite() {
  var mod = Process.findModuleByName('ntdll.dll');
  if (mod === null) return;
  var addr = mod.findExportByName('NtWriteFile');
  if (addr === null) return;
  Interceptor.attach(addr, {
    onEnter: function (args) {
      try {
        var len = args[6].toInt32();
        if (len <= 0 || len > 65536) return;
        emit('nt', 'NtWriteFile', len, hexOf(args[5], len, 4096));
      } catch (e) { /* ignore */ }
    }
  });
  send({ kind: 'note', api: 'NtWriteFile', msg: 'hooked' });
}

// WinUsb_WritePipe(hInterface, pipeId, buffer, bufferLength, bytesWritten, overlapped)
function attachWinUsbWrite() {
  var mod = Process.findModuleByName('winusb.dll');
  if (mod === null) {
    send({ kind: 'note', api: 'winusb.dll', msg: 'not loaded' });
    return;
  }
  var write = mod.findExportByName('WinUsb_WritePipe');
  if (write !== null) {
    Interceptor.attach(write, {
      onEnter: function (args) {
        try {
          emit('winusb-write', 'WinUsb_WritePipe', args[3].toInt32(),
               hexOf(args[2], args[3].toInt32(), 4096),
               { pipe: args[1].toInt32() });
        } catch (e) { /* ignore */ }
      }
    });
    send({ kind: 'note', api: 'WinUsb_WritePipe', msg: 'hooked' });
  }
}

// The bulk transfer may instead show up as a user-mode IOCTL on the device.
function attachIoctl() {
  var addr = null;
  ['kernelbase.dll', 'kernel32.dll'].forEach(function (mod) {
    if (addr !== null) return;
    var m = Process.findModuleByName(mod);
    if (m === null) return;
    var a = m.findExportByName('DeviceIoControl');
    if (a !== null) addr = a;
  });
  if (addr === null) return;
  Interceptor.attach(addr, {
    onEnter: function (args) {
      try {
        var code = args[1].toUInt32();
        var inLen = args[3].toInt32();
        if (inLen <= 0 || inLen > 65536) return;
        emit('ioctl', 'DeviceIoControl', inLen, hexOf(args[2], inLen, 4096),
             { code: code });
      } catch (e) { /* ignore */ }
    }
  });
  send({ kind: 'note', api: 'DeviceIoControl', msg: 'hooked' });
}

// HID reports often go out through hid.dll rather than a bare WriteFile.
// HidD_SetOutputReport(hDevice, lpReportBuffer, reportBufferLength)
function attachHidSet(exportName, lenIndex) {
  var mod = Process.findModuleByName('hid.dll');
  if (mod === null) {
    send({ kind: 'note', api: 'hid.dll', msg: 'not loaded' });
    return;
  }
  var addr = mod.findExportByName(exportName);
  if (addr === null) return;
  Interceptor.attach(addr, {
    onEnter: function (args) {
      try {
        var len = args[lenIndex].toInt32();
        if (len <= 0 || len > 65536) return;
        emit('hid-out', exportName, len, hexOf(args[1], len, 4096));
      } catch (e) { /* ignore */ }
    }
  });
  send({ kind: 'note', api: exportName, msg: 'hooked' });
}

attachHidSet('HidD_SetOutputReport', 2);
attachHidSet('HidD_SetFeature', 2);

// hid.dll may load when the device is opened, so retry for a while.
var hidTries = 0;
var hidTimer = setInterval(function () {
  hidTries += 1;
  if (Process.findModuleByName('hid.dll') !== null) {
    attachHidSet('HidD_SetOutputReport', 2);
    attachHidSet('HidD_SetFeature', 2);
    clearInterval(hidTimer);
  }
}, 500);

attachWrite('kernel32.dll', 'WriteFile');
attachWrite('kernelbase.dll', 'WriteFile');
attachNtWrite();
attachIoctl();
attachWinUsbWrite();

// winusb.dll may load when the app opens the handle, so retry for a while.
var tries = 0;
var timer = setInterval(function () {
  tries += 1;
  attachWinUsbWrite();
  if (tries >= 20) clearInterval(timer);
}, 500);

send({ kind: 'note', api: 'capture', msg: 'ready' });
"""


def main() -> None:
    pid = int(sys.argv[1])
    out = Path(sys.argv[2])
    seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 90.0

    out.parent.mkdir(parents=True, exist_ok=True)
    session = frida.attach(pid)
    script = session.create_script(JS)
    log = out.open("w", encoding="utf-8")
    deadline = time.time() + seconds

    def on_message(message, _data) -> None:
        payload = message.get("payload", message)
        log.write(json.dumps({"t": time.time(), "msg": payload}, ensure_ascii=False) + "\n")
        log.flush()
        if isinstance(payload, dict) and payload.get("kind") == "note":
            print(f"note: {payload.get('api')} {payload.get('msg')}", flush=True)

    script.on("message", on_message)
    script.load()
    print(f"capturing pid {pid} -> {out} for {seconds:.0f}s", flush=True)

    try:
        while time.time() < deadline:
            time.sleep(0.5)
    except KeyboardInterrupt:
        pass
    finally:
        log.close()
        session.detach()
        print("capture stopped", flush=True)


if __name__ == "__main__":
    main()
