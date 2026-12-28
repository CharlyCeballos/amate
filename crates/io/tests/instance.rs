//! One owner at a time, and nothing anybody asked to open is lost, whoever closes or dies.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use amate_io::instance::{Claim, Instance, Request};

const PATIENCE: Duration = Duration::from_secs(20);
/// Tell a copy of this test program what to do.
const CHILD_DIRECTORY: &str = "AMATE_TEST_DIRECTORY";
const CHILD_NAME: &str = "AMATE_TEST_NAME";
const CHILD_EXPECTS: &str = "AMATE_TEST_EXPECTS";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("amate-instance-{}-{unique}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn own(&self) -> Instance {
        match Instance::claim(&self.0, &request(&[])).unwrap() {
            Claim::Owner(instance) => instance,
            other => panic!("{other:?}"),
        }
    }

    fn claim_in_background(&self, arguments: &[&str]) -> JoinHandle<Claim> {
        let (directory, request) = (self.0.clone(), request(arguments));
        thread::spawn(move || Instance::claim(&directory, &request).unwrap())
    }

    fn pending(&self) -> usize {
        let names = fs::read_dir(&self.0).unwrap();
        names
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_str().unwrap().ends_with(".open")
            })
            .count()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leftover temporary directory must not hide the test's own result.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn request(arguments: &[&str]) -> Request {
    Request {
        directory: std::env::temp_dir(),
        arguments: arguments.iter().map(OsString::from).collect(),
    }
}

fn wait_until(what: &str, mut is_done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < PATIENCE, "never happened: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn next_requests(owner: &Instance) -> Vec<Request> {
    let mut requests = Vec::new();
    wait_until("a request", || {
        requests = owner.take_requests();
        !requests.is_empty()
    });
    requests
}

#[test]
fn the_second_one_hands_over_exactly_what_it_was_given() {
    let directory = TempDir::new();
    let owner = directory.own();
    owner.watch(|| ());
    let arguments = [
        "año 日本 😀.txt:12:3",
        "",
        "-n5",
        "two\nlines \"quoted\" \\",
    ];
    let second = directory.claim_in_background(&arguments);
    assert_eq!(next_requests(&owner), [request(&arguments)]);
    assert!(matches!(second.join().unwrap(), Claim::Delivered));

    // Without arguments it still says that somebody wants the window.
    let third = directory.claim_in_background(&[]);
    assert_eq!(next_requests(&owner), [request(&[])]);
    assert!(matches!(third.join().unwrap(), Claim::Delivered));
    assert_eq!(directory.pending(), 0);
}

#[test]
fn the_owner_is_woken_up_until_it_answers() {
    let directory = TempDir::new();
    let owner = directory.own();
    let (sender, wakes) = std::sync::mpsc::channel();
    owner.watch(move || {
        // The test may have ended.
        let _ = sender.send(());
    });
    let second = directory.claim_in_background(&["a.txt"]);
    for _ in 0..2 {
        wakes.recv_timeout(PATIENCE).unwrap();
    }
    assert!(!second.is_finished());
    assert_eq!(owner.take_requests().len(), 1);
    assert!(matches!(second.join().unwrap(), Claim::Delivered));
}

#[test]
fn whoever_waits_takes_over_when_the_owner_leaves_without_answering() {
    let directory = TempDir::new();
    let owner = directory.own();
    let second = directory.claim_in_background(&["a.txt"]);
    wait_until("the request", || directory.pending() == 1);
    drop(owner);
    let Claim::Owner(_second) = second.join().unwrap() else {
        panic!("nobody opened a.txt");
    };
    assert_eq!(directory.pending(), 0, "it would open a.txt twice");
}

#[test]
fn a_request_whose_sender_died_is_still_attended() {
    let directory = TempDir::new();
    {
        let _owner = directory.own();
        let mut sender = child(&directory.0, "a.txt", 0);
        wait_until("the request", || directory.pending() == 1);
        sender.kill().unwrap();
        sender.wait().unwrap();
    }
    // The owner ended too, without looking: whoever starts next has to open the file.
    let next = directory.own();
    next.watch(|| ());
    assert_eq!(next_requests(&next)[0].arguments, ["a.txt"]);
}

#[test]
fn a_request_still_being_written_is_not_read() {
    let directory = TempDir::new();
    let owner = directory.own();
    let half = directory.0.join("request-1.tmp");
    fs::write(&half, "/somewhere\0half a na").unwrap();
    owner.watch(|| ());
    let second = directory.claim_in_background(&["whole.txt"]);
    assert_eq!(next_requests(&owner), [request(&["whole.txt"])]);
    assert!(matches!(second.join().unwrap(), Claim::Delivered));
    assert!(half.exists());
}

#[test]
fn a_request_that_cannot_be_written_says_so_instead_of_waiting() {
    let directory = TempDir::new();
    let _owner = directory.own();
    let own_name = format!("request-{}.open", std::process::id());
    fs::create_dir_all(directory.0.join(own_name).join("x")).unwrap();
    let claim = Instance::claim(&directory.0, &request(&["a.txt"])).unwrap();
    assert!(matches!(claim, Claim::Undelivered(_)), "{claim:?}");
}

#[test]
fn of_many_processes_at_once_one_owns_and_gets_everything() {
    const PROCESSES: usize = 8;
    let directory = TempDir::new();
    fs::create_dir_all(&directory.0).unwrap();
    let children: Vec<Child> = (0..PROCESSES)
        .map(|index| child(&directory.0, &format!("{index}.txt"), PROCESSES))
        .collect();
    let outputs: Vec<String> = children
        .into_iter()
        .map(|child| {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        })
        .collect();
    let owners: Vec<&str> = outputs
        .iter()
        .filter_map(|output| output.lines().find_map(|line| line.split("OWNER ").nth(1)))
        .collect();
    let mut expected: Vec<String> = (0..PROCESSES).map(|index| format!("{index}.txt")).collect();
    expected.sort();
    assert_eq!(owners, [expected.join(" ")]);
}

/// Another process that claims the directory. It stays until it has seen `expected` names.
fn child(directory: &Path, name: &str, expected: usize) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process", "--nocapture"])
        .env(CHILD_DIRECTORY, directory)
        .env(CHILD_NAME, name)
        .env(CHILD_EXPECTS, expected.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Not a test of its own: what the processes started by `child` do.
#[test]
fn child_process() {
    let Some(directory) = std::env::var_os(CHILD_DIRECTORY) else {
        return;
    };
    let name = std::env::var(CHILD_NAME).unwrap();
    let expected: usize = std::env::var(CHILD_EXPECTS).unwrap().parse().unwrap();
    let claim = Instance::claim(Path::new(&directory), &request(&[&name])).unwrap();
    let Claim::Owner(owner) = claim else {
        assert!(matches!(claim, Claim::Delivered), "{claim:?}");
        return;
    };
    owner.watch(|| ());
    let mut names = vec![name];
    wait_until("every process", || {
        let requests = owner.take_requests().into_iter();
        names.extend(requests.map(|request| request.arguments[0].to_str().unwrap().to_owned()));
        names.len() >= expected
    });
    names.sort();
    println!("OWNER {}", names.join(" "));
}
