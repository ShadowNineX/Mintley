// Run after building the SDK examples for wasm32 with the documented flags.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const base = 'target/wasm32-unknown-unknown/release/examples/';
const identifier = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 13 + 128) & 255));
function load(name, { trapOnReply = false } = {}) {
  const module = new WebAssembly.Module(fs.readFileSync(`${base}${name}.wasm`));
  let instance, ready = false, calls = 0, page;
  const mintley = {
    request(operation, ptr, len) {
      assert.equal(operation, 5);
      assert.equal(Buffer.from(instance.exports.memory.buffer, ptr, len).toString(), "id");
      calls++;
      return 1;
    },
    poll_request(id, ptr, capacity) {
      assert.equal(id, 1);
      if (!ready) return 0;
      if (trapOnReply) throw new WebAssembly.RuntimeError('injected reply trap');
      const bytes = identifier;
      assert.ok(capacity >= bytes.length);
      new Uint8Array(instance.exports.memory.buffer, ptr, bytes.length).set(bytes);
      return bytes.length + 1;
    },
    cancel_request() { throw new Error('unexpected cancellation'); },
    show(title, titleLen, body, bodyLen) {
      assert.equal(page, undefined, 'duplicate page');
      const memory = instance.exports.memory.buffer;
      page = [Buffer.from(memory, title, titleLen).toString(), Buffer.from(memory, body, bodyLen).toString()];
      return 0;
    },
    notify() { return 0; },
    local_minutes() { return 600; },
  };
  instance = new WebAssembly.Instance(module, { mintley });
  return { instance, complete: () => { ready = true; }, calls: () => calls, page: () => page };
}
for (const name of ['events', 'async_app']) {
  // Trap inside the reply import on the second turn. Discard the failed
  // instance as the firmware does, then launch the same image afresh.
  const failed = load(name, { trapOnReply: true });
  assert.equal(failed.instance.exports.mintley_main(), -2147483648);
  failed.complete();
  assert.throws(() => failed.instance.exports.mintley_main(), {
    name: 'RuntimeError', message: 'injected reply trap',
  });
  assert.equal(failed.calls(), 1);
  assert.equal(failed.page(), undefined);

  const guest = load(name);
  assert.equal(guest.instance.exports.mintley_main(), -2147483648);
  assert.equal(guest.instance.exports.mintley_main(), -2147483648);
  assert.equal(guest.calls(), 1);
  const other = load('notes');
  assert.equal(other.instance.exports.mintley_main(), 0);
  guest.complete();
  assert.equal(guest.instance.exports.mintley_main(), 0);
  assert.equal(guest.calls(), 1);
  assert.deepEqual(guest.page(), ['Device', identifier.toString('hex')]);
}
console.log('event and async guest re-entry and injected reply traps passed');

// Exercise the combined example in fresh Wasm instances with a deterministic
// test host; the ESP smoke test separately validates the real permission path.
function loggerHost() {
  let saved = null, registration = null, registrations = 0, rejectRegistration = false;
  let sample = Buffer.from('Mintley Test Sensor');
  function guest() {
    const module = new WebAssembly.Module(fs.readFileSync(`${base}sensor_logger.wasm`));
    let instance, pending = null, nextId = 1, ready = false;
    const api = {
      request(operation, ptr, len) {
        assert.equal(pending, null);
        const payload = Buffer.from(new Uint8Array(instance.exports.memory.buffer, ptr, len));
        pending = { id: nextId++, operation, payload };
        ready = false;
        return pending.id;
      },
      poll_request(id, ptr, capacity) {
        assert.equal(pending.id, id);
        if (!ready) return 0;
        const { operation, payload } = pending;
        pending = null;
        let output = Buffer.alloc(0);
        if (operation === 3 && payload.equals(Buffer.from('documents\nread sensorlog'))) {
          if (saved === null) return -4;
          output = saved;
        } else if (operation === 3 && payload.subarray(0, 25).equals(Buffer.from('documents\nsave sensorlog\n'))) {
          saved = Buffer.from(payload.subarray(25));
        } else if (operation === 4) {
          assert.deepEqual(payload, Buffer.from('d2bbccddeeff0300', 'hex'));
          output = sample;
        } else if (operation === 6) {
          assert.equal(payload.length, 21);
          assert.equal(payload[5], 2);
          assert.equal(payload.readUInt16LE(18), (1 << 3) | (1 << 4));
          if (rejectRegistration) return -5;
          if (registration === null) {
            registration = Buffer.from(payload);
            registrations++;
          } else {
            assert.deepEqual(payload, registration);
          }
        } else { throw new Error(`unexpected logger operation ${operation}`); }
        assert.ok(output.length <= capacity);
        new Uint8Array(instance.exports.memory.buffer, ptr, output.length).set(output);
        return output.length + 1;
      },
      cancel_request() { throw new Error('unexpected cancellation'); },
      show(title, titleLen, body, bodyLen) {
        const memory = instance.exports.memory.buffer;
        api.page = [Buffer.from(memory, title, titleLen).toString(), Buffer.from(memory, body, bodyLen).toString()];
        return 0;
      },
    };
    instance = new WebAssembly.Instance(module, { mintley: api });
    return { instance, api, complete() { ready = true; } };
  }
  function finish(guest, name, ...args) {
    let value = guest.instance.exports[name](...args);
    for (let turns = 0; value === -2147483648 && turns < 8; turns++) {
      guest.complete();
      value = guest.instance.exports[name](...args);
    }
    return value;
  }
  const setup = guest();
  assert.equal(finish(setup, 'mintley_main'), 0);
  assert.equal(registrations, 1);
  assert.equal(saved.toString(), 'Waiting for sample');
  assert.equal(load('notes').instance.exports.mintley_main(), 0);
  const background = guest();
  assert.equal(finish(background, 'mintley_service', 0), 0);
  assert.deepEqual(saved, sample);
  const viewer = guest();
  assert.equal(finish(viewer, 'mintley_main'), 0);
  assert.deepEqual(viewer.api.page, ['Sensor log', sample.toString()]);
  assert.equal(registrations, 1, 'reopening must not duplicate a live registration');

  // Model a restart: Documents survive but the host's registrations do not.
  registration = null;
  const reopened = guest();
  assert.equal(finish(reopened, 'mintley_main'), 0);
  assert.deepEqual(reopened.api.page, ['Sensor log', sample.toString()]);
  assert.equal(registrations, 2, 'reopening must restore the lost registration');
  sample = Buffer.from('New sensor reading');
  assert.equal(finish(guest(), 'mintley_service', 0), 0);
  assert.deepEqual(saved, sample);

  // Registration failure is reported while still showing the saved reading.
  rejectRegistration = true;
  const failed = guest();
  assert.equal(finish(failed, 'mintley_main'), 1);
  assert.deepEqual(failed.api.page, ['Sensor log', sample.toString()]);
}
loggerHost();
console.log('sensor logger setup, idempotent reopen, restart and saved value passed');
