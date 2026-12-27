import { type Recording, RecordingError, request, sessionPath } from "./api";

type Part = { id: string; index: number; blob: Blob };

function open() {
  return new Promise<IDBDatabase>((resolve, reject) => {
    const connection = indexedDB.open("marginalia-recordings", 1);
    connection.onupgradeneeded = () => {
      connection.result.createObjectStore("parts", {
        keyPath: ["id", "index"],
      });
    };
    connection.onsuccess = () => resolve(connection.result);
    connection.onerror = () => reject(new Error("無法開啟瀏覽器的暫存空間。"));
  });
}

function transact<T>(
  db: IDBDatabase,
  action: (store: IDBObjectStore) => IDBRequest<T>,
) {
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction("parts", "readwrite", { durability: "strict" });
    const operation = action(tx.objectStore("parts"));
    tx.oncomplete = () => resolve(operation.result);
    tx.onabort = () => reject(new Error("暫存失敗，請檢查可用空間。"));
  });
}

const writerKey = (id: string) => `marginalia-recording-writer-${id}`;
export const writerFor = (id: string) => localStorage.getItem(writerKey(id));
export function rememberWriter(id: string, writer: string) {
  localStorage.setItem(writerKey(id), writer);
}

export async function pendingParts() {
  const db = await open();
  try {
    const keys = await transact(db, (store) => store.getAllKeys());
    const ids = new Set(keys.map((key) => (key as [string, number])[0]));
    const held = await navigator.locks?.query();
    return {
      ids: Array.from(ids),
      held: new Set(held?.held?.map((l) => l.name)),
    };
  } finally {
    db.close();
  }
}

export function permanent(error: unknown) {
  return (
    error instanceof RecordingError &&
    (error.status === 404 || error.status === 409)
  );
}

export async function spool(id: string, force = false) {
  const db = await open();
  const range = IDBKeyRange.bound([id, 0], [id, Number.MAX_SAFE_INTEGER]);
  const auth = { writer: writerFor(id) };
  let transfer: Promise<void> | null = null;
  let rejected: unknown;
  // Keep one blob in flight. The next capture writes to disk independently,
  // including while a slow network request is blocked or being retried.
  async function upload() {
    for (;;) {
      const part: Part | undefined = await transact(db, (store) =>
        store.get(range),
      );
      if (!part) return;
      await request(
        `${sessionPath(id)}/chunks/${part.index}`,
        "PUT",
        part.blob,
        auth,
      );
      await transact(db, (store) => store.delete([id, part.index]));
    }
  }
  function drain() {
    if (rejected) return Promise.reject(rejected);
    transfer ??= upload()
      .catch((error) => {
        if (permanent(error)) rejected = error;
        throw error;
      })
      .finally(() => {
        transfer = null;
      });
    return transfer;
  }
  return {
    add(index: number, blob: Blob) {
      return transact(db, (store) => store.add({ id, index, blob }));
    },
    drain,
    async finish(expected?: number) {
      // An older drain may already have read an empty queue before the final write.
      await transfer?.catch((error) => {
        if (permanent(error)) throw error;
      });
      await drain();
      const current = await request<Recording>(sessionPath(id));
      const chunks = expected ?? current.nextChunk;
      if (!chunks) throw new Error("沒有可復原的分段。");
      const result = await request<Recording>(
        `${sessionPath(id)}/finish${force ? "?force=true" : ""}`,
        "POST",
        { chunks },
        auth,
      );
      localStorage.removeItem(writerKey(id));
      return result;
    },
    async discard() {
      await request(
        `${sessionPath(id)}?pending=true&force=${force}`,
        "DELETE",
        undefined,
        auth,
      );
      await transact(db, (store) => store.delete(range));
      localStorage.removeItem(writerKey(id));
    },
    async download() {
      // Blob references stay disk-backed. The bytes form a raw continuation
      // when the container header was already acknowledged by the server.
      const parts: Part[] = await transact(db, (store) => store.getAll(range));
      if (!parts.length) throw new Error("沒有剩餘的本機分段。");
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob(parts.map((p) => p.blob)));
      link.download = `recording-${id}-from-${parts[0].index}.bin`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 60000);
    },
    async clear() {
      await transact(db, (store) => store.delete(range));
      localStorage.removeItem(writerKey(id));
    },
    close: () => db.close(),
  };
}

export async function exclusive<T>(id: string, fn: () => Promise<T>) {
  if (!navigator.locks) return fn();
  return navigator.locks.request(
    `marginalia-recording-${id}`,
    { ifAvailable: true },
    (lock) => {
      if (!lock) throw new Error("另一個分頁正在錄製或儲存這筆資料。");
      return fn();
    },
  );
}
