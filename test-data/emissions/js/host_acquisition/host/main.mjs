import assert from 'node:assert/strict';
import { createHostSnapshot } from '../out/js/host_snapshot.js';

let ownerReads = 0;
let pickReads = 0;
let peekReads = 0;
let calls = 0;
const first = () => {
  calls++;
  return 'first';
};
const owner = {
  get pick() {
    assert.equal(this, owner);
    return ++pickReads === 1 ? first : () => 'second';
  },
  get peek() {
    assert.equal(this, owner);
    peekReads++;
    return () => 'peek from first owner';
  },
};
const otherOwner = { pick: () => 'wrong owner', peek: () => 'wrong owner' };
const host = {
  get api() {
    assert.equal(this, host);
    return ++ownerReads === 1 ? owner : otherOwner;
  },
};

const packageHandle = createHostSnapshot(host);
assert.deepEqual([ownerReads, pickReads, peekReads, calls], [1, 1, 1, 0]);
Object.defineProperty(owner, 'pick', { value: () => 'changed after creation' });
assert.equal(packageHandle.api.read(), 'first');
assert.equal(packageHandle.api.read(), 'first');
assert.equal(packageHandle.api.look(), 'peek from first owner');
assert.deepEqual([ownerReads, pickReads, peekReads, calls], [1, 1, 1, 2]);

class Provider {
  #calls = 0;

  constructor(label) { this.label = label; }

  pick() {
    this.#calls++;
    return this.peek();
  }

  peek() { return `${this.label}:${this.#calls}`; }
}

const left = new Provider('left');
const right = new Provider('right');
const leftHost = { api: left };
const leftPackage = createHostSnapshot(leftHost);
const rightPackage = createHostSnapshot({ api: right });
assert.equal(leftPackage.api.read(), 'left:1');
assert.equal(rightPackage.api.read(), 'right:1');
left.pick = () => 'replacement';
leftHost.api = right;
left.label = 'updated';
assert.equal(leftPackage.api.read(), 'updated:2');
assert.equal(leftPackage.api.look(), 'updated:2');
assert.equal(rightPackage.api.look(), 'right:1');

const callable = new Proxy(function () { return this.label; }, {
  get(target, key, receiver) {
    assert.notEqual(key, 'bind');
    return Reflect.get(target, key, receiver);
  },
});
const proxyOwner = { label: 'proxy', pick: callable, peek: () => 'peek' };
assert.equal(createHostSnapshot({ api: proxyOwner }).api.read(), 'proxy');

const wrongShape = createHostSnapshot({ api: { pick: 17, peek: () => 'peek' } });
assert.equal(wrongShape.api.look(), 'peek');
assert.throws(() => wrongShape.api.read(), TypeError);
assert.throws(() => createHostSnapshot({ api: {} }), /missing host item: api.peek/);
assert.throws(() => createHostSnapshot({}), /missing host item: api.peek/);
console.log('host acquisition ok');
