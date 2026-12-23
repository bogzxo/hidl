//! Every order in which the threads of a pool can meet. Loom fails if one of them leaves a thread asleep.
use loom::{
    model,
    sync::{Arc, Condvar, Mutex},
    thread,
};
#[path = "../src/pool/queue.rs"]
#[allow(dead_code)]
mod queue;
use queue::{Parts, Queue};

#[test]
fn a_queue_that_ends_wakes_all_who_wait() {
    model(|| {
        let queue = Arc::new(Queue::<u8>::new());
        let workers = [0, 1].map(|_| {
            let queue = queue.clone();
            thread::spawn(move || assert_eq!(queue.take(), None))
        });
        queue.end();
        for worker in workers {
            worker.join().unwrap();
        }
    });
}

#[test]
fn all_work_is_done_before_the_end() {
    model(|| {
        let queue = Arc::new(Queue::new());
        let work = |queue: &Queue<i32>| {
            let mut sum = 0;
            while let Some(work) = queue.take() {
                sum += work;
            }
            sum
        };
        let other = queue.clone();
        let other = thread::spawn(move || work(&other));
        queue.give([1]);
        queue.give([2]);
        queue.end();
        let own = work(&queue);
        assert_eq!(own + other.join().unwrap(), 3);
    });
}

#[test]
fn a_loop_goes_on_after_its_last_part() {
    model(|| {
        let parts = Arc::new(Parts::new(3));
        let others = [0, 1].map(|_| {
            let parts = parts.clone();
            thread::spawn(move || parts.done())
        });
        parts.done();
        parts.wait();
        for other in others {
            other.join().unwrap();
        }
    });
}
