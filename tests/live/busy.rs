//! A computer that has more to do than it can.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, NORMAL_PRIORITY_CLASS, SetThreadAffinityMask, SetThreadPriority,
    THREAD_PRIORITY_HIGHEST,
};

use crate::program;
use crate::stage::{Stage, until, wait};

/// Threads that never have a break, all on one processor core. The computer has all the others
/// for everybody else.
struct Crowd {
    is_over: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Crowd {
    fn new(core: usize, count: usize) -> Self {
        let is_over = Arc::new(AtomicBool::new(false));
        let start = |_| {
            let is_over = is_over.clone();
            thread::spawn(move || {
                // SAFETY: this only changes where and when the thread itself runs. Games have
                // threads as urgent as this.
                unsafe {
                    SetThreadAffinityMask(GetCurrentThread(), core);
                    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                }
                while !is_over.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            })
        };
        let threads = (0..count).map(start).collect();
        Self { is_over, threads }
    }
}

impl Drop for Crowd {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[test]
fn busy_programs_hold_up_nobody() {
    let stage = Stage::with("", 3);
    until("they are tiles", || {
        stage.is_settled(&["app 0", "app 1", "app 2"])
    });
    let _crowd = Crowd::new(stage.leave_one_core(), 4);
    wait(0.2);
    let start = Instant::now();
    let mut longest: f64 = 0.0;
    while start.elapsed() < Duration::from_secs(2) {
        for action in ["workspace 2", "workspace 1", "toggle-split", "focus left"] {
            longest = longest.max(stage.act(action));
        }
        wait(0.05);
    }
    println!("the longest answer took {:.1} ms", longest * 1e3);
    assert!(longest < 0.1, "{longest}");

    stage.tell("app 0", program::OPEN, 3);
    until("there is a new one", || stage.find("app 3").is_some());
    let start = Instant::now();
    until("it is a tile", || stage.is_settled(&["app 3"]));
    let took = start.elapsed().as_secs_f64();
    println!("the new window was a tile after {:.1} ms", took * 1e3);
    assert!(took < 0.5, "{took}");
}

#[test]
fn a_program_that_it_runs_is_as_urgent_as_any_other() {
    let stage = Stage::with("", 1);
    let own = std::env::current_exe().unwrap();
    // Without a console of its own, which could show up on the desktop of whoever runs this.
    let command = format!(
        "spawn /B \"{}\" --exact another_program --ignored",
        own.display()
    );
    stage.act(&command);
    until("it is there", || stage.find("spawned 0").is_some());
    assert_eq!(stage.urgency("spawned 0"), NORMAL_PRIORITY_CLASS);
    assert_eq!(stage.urgency("app 0"), NORMAL_PRIORITY_CLASS);
}
