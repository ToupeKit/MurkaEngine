//! The music worker thread (`docs/ARCHITECTURE.md` §5, §9): decodes streamed sounds into
//! one ring buffer per playing copy, about [`AHEAD_SECONDS`] ahead of the mixer, so the
//! audio callback never decodes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Producer, RingBuffer};

use crate::decode::{EncodedSound, Reader};
use crate::mixer::StreamSource;

/// How much decoded music each ring buffer holds.
pub const AHEAD_SECONDS: f64 = 0.5;

/// How often the worker tops the buffers up. A tenth of the buffer, so a late wake-up
/// (a busy phone) still leaves plenty in it.
const POLL: Duration = Duration::from_millis(20);

struct Job {
    data: Arc<EncodedSound>,
    looped: bool,
    reader: Option<Reader>,
    out: Producer<f32>,
    done: Arc<AtomicBool>,
    /// Decoded samples that did not fit yet.
    carry: Vec<f32>,
    carry_at: usize,
    /// The previous pass from the start decoded nothing (a loop of an empty file).
    empty_pass: bool,
}

enum Message {
    Start(Job),
    Shutdown,
}

/// The worker thread; stopped when dropped.
pub(crate) struct Worker {
    tx: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn spawn() -> std::io::Result<Worker> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("murka-music".to_owned())
            .spawn(move || run(rx))?;
        Ok(Worker {
            tx,
            thread: Some(thread),
        })
    }

    /// Starts decoding `data` for a new voice; returns the voice's end of the ring buffer.
    pub(crate) fn start(&self, data: Arc<EncodedSound>, looped: bool) -> Option<StreamSource> {
        let (source, job) = new_stream(data, looped);
        self.tx.send(Message::Start(job)).ok()?;
        Some(source)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn new_stream(data: Arc<EncodedSound>, looped: bool) -> (StreamSource, Job) {
    let channels = data.channels.clamp(1, 2);
    // `load` refuses higher rates; the bound also keeps a hand-made `EncodedSound` from
    // asking for gigabytes here.
    let rate = data.rate.min(crate::decode::MAX_SAMPLE_RATE);
    let capacity = ((f64::from(rate) * AHEAD_SECONDS) as usize * usize::from(channels)).max(1024);
    let (producer, consumer) = RingBuffer::new(capacity);
    let done = Arc::new(AtomicBool::new(false));
    let source = StreamSource {
        samples: consumer,
        done: Arc::clone(&done),
        rate: data.rate,
        channels,
    };
    let job = Job {
        data,
        looped,
        reader: None,
        out: producer,
        done,
        carry: Vec::new(),
        carry_at: 0,
        empty_pass: false,
    };
    (source, job)
}

fn run(rx: Receiver<Message>) {
    let mut jobs: Vec<Job> = Vec::new();
    loop {
        let message = if jobs.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(POLL)
        };
        match message {
            Ok(Message::Start(mut job)) => {
                // Fill the new buffer at once: the voice starts as soon as possible.
                if fill_guarded(&mut job) {
                    jobs.push(job);
                }
            }
            Ok(Message::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        jobs.retain_mut(fill_guarded);
    }
}

/// [`fill`], where a decoder panic on a malformed file ends that one stream (like a broken
/// packet) instead of the worker thread, which every other playing music needs.
fn fill_guarded(job: &mut Job) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fill(job))) {
        Ok(going) => going,
        Err(_) => {
            job.reader = None;
            finish(job)
        }
    }
}

/// Tops up the job's ring buffer. `false` when the job is over (the stream ended, or the
/// voice is gone).
fn fill(job: &mut Job) -> bool {
    if job.out.is_abandoned() {
        return false;
    }
    loop {
        // What is left of the last packet goes first.
        while job.carry_at < job.carry.len() {
            if job.out.push(job.carry[job.carry_at]).is_err() {
                return true;
            }
            job.carry_at += 1;
        }
        if job.out.slots() == 0 {
            return true;
        }
        if job.reader.is_none() {
            match Reader::open(Arc::clone(&job.data.bytes), job.data.extension.as_deref()) {
                Ok(r) => job.reader = Some(r),
                Err(_) => return finish(job),
            }
        }
        let Some(reader) = job.reader.as_mut() else {
            return finish(job);
        };
        job.carry_at = 0;
        match reader.next_f32(&mut job.carry) {
            Ok(true) => job.empty_pass = false,
            // A broken packet in the middle ends the music like the end of the file.
            Ok(false) | Err(_) => {
                job.carry.clear();
                if job.looped && !job.empty_pass {
                    job.reader = None;
                    job.empty_pass = true;
                } else {
                    return finish(job);
                }
            }
        }
    }
}

fn finish(job: &mut Job) -> bool {
    job.done.store(true, Ordering::Release);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_holds_half_a_second() {
        let data = Arc::new(EncodedSound {
            bytes: Arc::from(Vec::new()),
            extension: None,
            rate: 44100,
            channels: 2,
            duration: None,
        });
        let (source, job) = new_stream(data, false);
        assert_eq!(source.samples.buffer().capacity(), 44100);
        assert_eq!(job.out.buffer().capacity(), 44100);
    }

    #[test]
    fn a_broken_stream_ends() {
        let data = Arc::new(EncodedSound {
            bytes: Arc::from(vec![1u8, 2, 3]),
            extension: Some("ogg".to_owned()),
            rate: 8000,
            channels: 1,
            duration: None,
        });
        let (source, mut job) = new_stream(data, true);
        assert!(!fill(&mut job));
        assert!(source.done.load(Ordering::Acquire));
    }
}
