import { type Recording, request, sessionPath } from "./api";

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

export async function spool(id: string) {
  const db = await open();
  const range = IDBKeyRange.bound([id, 0], [id, Number.MAX_SAFE_INTEGER]);
  let transfer: Promise<void> | null = null;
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
      );
      await transact(db, (store) => store.delete([id, part.index]));
    }
  }
  function drain() {
    transfer ??= upload().finally(() => {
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
      await transfer;
      await drain();
      const current = await request<Recording>(sessionPath(id));
      const chunks = expected ?? current.nextChunk;
      if (!chunks) throw new Error("沒有可復原的分段。");
      return request<Recording>(`${sessionPath(id)}/finish`, "POST", {
        chunks,
      });
    },
    async discard() {
      await request(sessionPath(id), "DELETE");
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
