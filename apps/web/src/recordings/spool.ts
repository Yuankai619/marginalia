import { type Recording, RecordingError, request, sessionPath } from "./api";

type Part = { id: string; index: number; blob: Blob };

function open() {
  return new Promise<IDBDatabase>((resolve, reject) => {
    const connection = indexedDB.open("marginalia-recordings", 2);
    connection.onupgradeneeded = () => {
      const db = connection.result;
      if (!db.objectStoreNames.contains("parts"))
        db.createObjectStore("parts", { keyPath: ["id", "index"] });
      db.createObjectStore("writers");
    };
    // Only the owner closes the database. A pending upgrade must wait for
    // spool.close() so an active recorder can still commit its final parts.
    connection.onsuccess = () => resolve(connection.result);
    connection.onblocked = () => {
      connection.onsuccess = () => connection.result.close();
      reject(new Error("請先關閉舊版錄製分頁，再重試。"));
    };
    connection.onerror = () => reject(new Error("無法開啟瀏覽器的暫存空間。"));
  });
}

function transact<T>(
  db: IDBDatabase,
  action: (store: IDBObjectStore) => IDBRequest<T>,
  name: "parts" | "writers" = "parts",
) {
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction(name, "readwrite", { durability: "strict" });
    const operation = action(tx.objectStore(name));
    tx.oncomplete = () => resolve(operation.result);
    tx.onabort = () => reject(new Error("暫存失敗，請檢查可用空間。"));
  });
}

// Keep unfinished captures from v1. Only retire the old value after a durable commit.
async function migrateWriters(db: IDBDatabase) {
  const prefix = "marginalia-recording-writer-";
  let keys: string[];
  try {
    keys = Object.keys(localStorage).filter((key) => key.startsWith(prefix));
  } catch {
    return;
  }
  for (const key of keys) {
    const id = key.slice(prefix.length);
    const writer = localStorage.getItem(key);
    if (!writer || !/^[0-9a-f]{32}$/.test(id) || !/^[0-9a-f]{32}$/.test(writer))
      continue;
    await transact(db, (store) => store.put(writer, id), "writers");
    localStorage.removeItem(key);
  }
}

// The list renders synchronously after pendingParts resolves. Keep only ids
// here. A recovery operation always reads the actual writer from IndexedDB.
let writerIds = new Set<IDBValidKey>();
export const writerFor = (id: string) => writerIds.has(id);

export async function pendingParts() {
  const db = await open();
  try {
    await migrateWriters(db);
    const writers = await transact(
      db,
      (store) => store.getAllKeys(),
      "writers",
    );
    const keys = await transact(db, (store) => store.getAllKeys());
    const ids = new Set(keys.map((key) => (key as [string, number])[0]));
    const held = await navigator.locks?.query();
    writerIds = new Set(writers);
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

export async function spool(
  id: string,
  mode: boolean | { writer: string } = false,
) {
  const db = await open();
  const range = IDBKeyRange.bound([id, 0], [id, Number.MAX_SAFE_INTEGER]);
  let writer: string | undefined;
  try {
    if (typeof mode !== "boolean") {
      // Do not start MediaRecorder until the writer survives a process crash.
      await transact(db, (store) => store.add(mode.writer, id), "writers");
      writer = mode.writer;
      writerIds.add(id);
    } else {
      await migrateWriters(db);
      writer = await transact(db, (store) => store.get(id), "writers");
    }
  } catch (error) {
    db.close();
    throw error;
  }
  const auth = { writer };
  const force = mode === true && !writer;
  const forget = async () => {
    await transact(db, (store) => store.delete(id), "writers");
    writerIds.delete(id);
  };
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
      // Takeover may only finalize the server prefix. Preserve any local tail
      // for export even when that prefix is now a completed recording.
      if (!force) await drain();
      const current = await request<Recording>(sessionPath(id));
      const chunks = expected ?? current.nextChunk;
      if (!chunks)
        throw new Error(
          force
            ? "伺服器沒有可復原的分段。若這台裝置仍有暫存，請先匯出本機分段。"
            : "沒有可復原的分段。",
        );
      const result = await request<Recording>(
        `${sessionPath(id)}/finish${force ? "?force=true" : ""}`,
        "POST",
        { chunks },
        auth,
      );
      await forget();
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
      await forget();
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
