import { useCallback, useEffect, useRef, useState } from "react";
import { data } from "./data";
import { jobFinished, mergeJob } from "./job-view";
import type { Job, JobRequest } from "./types";

/**
 * A course's background jobs, live. They run on the server, so this reads the server's list on every mount: a reload
 * or a change of page never loses sight of one. `onFinish` fires once for each job seen going from active to finished.
 */
export function useJobs(courseId: string, onFinish?: (job: Job) => void) {
  const [jobs, setJobs] = useState<Job[]>([]);
  const active = useRef(new Set<string>());
  const [finished, setFinished] = useState<string[]>([]);
  const unread = useRef(true); // the list could not be read yet, so there may be jobs this page does not know of
  const finish = useRef(onFinish);
  finish.current = onFinish;

  const see = useCallback((job: Job) => {
    if (!jobFinished(job)) active.current.add(job.id);
    else if (active.current.delete(job.id)) {
      setFinished((old) => [...old, job.id]);
      finish.current?.(job);
    }
  }, []);
  const sync = useCallback(async () => {
    try {
      const next = await data.jobs(courseId);
      unread.current = false;
      setJobs(next);
      next.forEach(see);
    } catch {
      unread.current = true;
      /* The stream reconnects and the next poll tries again. */
    }
  }, [courseId, see]);

  useEffect(() => {
    if (!data.editable) return;
    active.current.clear();
    setJobs([]);
    setFinished([]);
    void sync();
    const events =
      data.mode === "local" && window.EventSource
        ? new EventSource("/api/events")
        : null;
    events?.addEventListener("job", (event) => {
      const job = JSON.parse((event as MessageEvent).data) as Job;
      if (job.course !== courseId) return;
      setJobs((old) => mergeJob(old, job));
      see(job);
    });
    // Whatever happened while the connection was down is in the list, not in the stream.
    events?.addEventListener("open", () => void sync());
    const poll = setInterval(
      () => (active.current.size || unread.current) && void sync(),
      5000,
    );
    return () => {
      events?.close();
      clearInterval(poll);
    };
  }, [courseId, sync, see]);

  const start = async (request: JobRequest) => {
    const { id } = await data.createJob(courseId, request);
    active.current.add(id);
    await sync();
    return id;
  };
  const cancel = async (id: string) => {
    const job = await data.cancelJob(id);
    setJobs((old) => mergeJob(old, job));
    see(job);
  };
  return {
    jobs,
    /** Jobs that ended while this page was open. */
    finished,
    start,
    cancel,
  };
}
