// A worker as something to call: call(op, ...args) resolves to what it answers.

export function connect(worker) {
  const waiting = new Map();
  let sent = 0;
  let broken = null;
  const fail = error => {
    broken = error;
    for (const { reject } of waiting.values()) reject(error);
    waiting.clear();
  };
  worker.onmessage = ({ data: { id, value, error } }) => {
    const wait = waiting.get(id);
    waiting.delete(id);
    if (error === undefined) wait?.resolve(value);
    else wait?.reject(new Error(error));
  };
  // The worker itself would not start.
  worker.onerror = event => fail(new Error(event.message || 'the worker could not be started'));
  return {
    call: (op, ...args) => new Promise((resolve, reject) => {
      if (broken) return reject(broken);
      const id = ++sent;
      waiting.set(id, { resolve, reject });
      worker.postMessage({ id, op, args });
    }),
    // Stops the worker, and its memory goes with it.
    close: () => {
      worker.terminate();
      fail(new Error('stopped'));
    },
  };
}
