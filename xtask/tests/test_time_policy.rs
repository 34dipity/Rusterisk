use std::path::Path;
use xtask::test_time_policy::inspect;

#[test]
fn real_sleeps_and_private_timeouts_are_rejected_even_inside_macros() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/tests/io.rs");
    for source in [
        "async fn read() { tokio::time::sleep(delay).await; }",
        "fn watch() { std::thread::sleep(delay); }",
        "async fn read() { tokio::select! { _ = tokio::time::timeout(delay, ready) => {} } }",
        "use tokio::time::timeout as guard; async fn read() { guard(delay, ready).await; }",
        "use std::thread; fn wait() { thread::sleep(delay); }",
    ] {
        assert!(!inspect(path, source)?.is_empty(), "{source}");
    }
    Ok(())
}

#[test]
fn native_receives_and_request_clients_use_shared_deadlines() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/tests/fixture.rs");
    for source in [
        "fn wait() { chan.recv_timeout(Duration::from_secs(7)); }",
        "fn wait() { stream.set_read_timeout(Some(std::time::Duration::from_secs(2))); }",
        "fn wait() { stream.set_write_timeout(Some(Duration::from_millis(50))); }",
        "fn wait() { TcpStream::connect_timeout(addr, Duration::from_secs(4)); }",
        "fn wait() { Client::builder().timeout(Duration::from_secs(9)); }",
    ] {
        assert!(!inspect(path, source)?.is_empty(), "{source}");
    }
    let shared = "fn wait() { client.timeout(Wait::Ready.duration()); }";
    assert!(inspect(path, shared)?.is_empty());
    Ok(())
}

#[test]
fn test_only_methods_and_resumed_clocks_require_shared_waits() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/src/worker.rs");
    for source in [
        "#[cfg(test)] impl Worker { async fn read() { tokio::time::timeout(delay, ready).await; } }",
        "impl Worker { #[cfg(test)] async fn read() { std::thread::sleep(delay); } }",
        "use tokio::time::resume as wall; #[tokio::test(start_paused = true)] async fn read() { wall(); tokio::time::sleep(delay).await; }",
        "#[tokio::test(start_paused = true)] async fn read() { if real { tokio::time::resume(); } tokio::time::sleep(delay).await; }",
    ] {
        assert!(!inspect(path, source)?.is_empty(), "{source}");
    }
    let paused = "#[tokio::test(flavor = \"current_thread\", start_paused = true)] async fn clock() { tokio::time::sleep(delay).await; }";
    assert!(inspect(path, paused)?.is_empty());
    Ok(())
}

#[test]
fn test_modules_are_checked_and_paused_timers_preserve_their_clock() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/src/worker.rs");
    let source = "async fn serve() { tokio::time::timeout(limit, read()).await; }
        #[cfg(test)] mod tests { async fn read() { tokio::time::timeout(limit, read()).await; } }";
    assert_eq!(inspect(path, source)?.len(), 1);
    let paused = "#[tokio::test(start_paused = true)] async fn clock() {
        tokio::time::sleep(period).await; tokio::time::advance(period).await; }";
    assert!(inspect(path, paused)?.is_empty());
    assert!(inspect(path, "fn work() { observer.timeout(); }")?.is_empty());
    Ok(())
}

const CLOCK_NAME: &str = "let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();";

#[test]
fn a_test_directory_never_takes_its_name_from_the_clock_alone() -> Result<(), syn::Error> {
    let name = format!("fn fixture() {{ {CLOCK_NAME} fs::create_dir(path(stamp))?; }}");
    for (path, source) in [
        ("xtask/tests/cli.rs", name.clone()),
        ("xtask/src/runner/tests/fixture.rs", name.clone()),
        (
            "xtask/src/runner.rs",
            format!("#[cfg(test)] mod tests {{ {name} }}"),
        ),
        ("xtask/tests/cli.rs", format!("impl Fixture {{ {name} }}")),
        (
            "xtask/tests/cli.rs",
            format!("fn counted() {{ NEXT.fetch_add(1, Ordering::Relaxed); }} {name}"),
        ),
    ] {
        let findings = inspect(Path::new(path), &source)?;
        assert_eq!(findings.len(), 1, "{source}");
        assert!(findings[0].detail.contains("numbered"), "{source}");
    }
    Ok(())
}

#[test]
fn a_clock_reading_inside_a_macro_names_no_test_directory() -> Result<(), syn::Error> {
    let path = Path::new("xtask/tests/cli.rs");
    for argument in [
        "format!(\"fixture-{}\", SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos())",
        "path(format!(\"{}\", path(format!(\"{}\", UNIX_EPOCH.elapsed()?.as_nanos()))))",
    ] {
        let source = format!("fn fixture() {{ fs::create_dir({argument})?; }}");
        assert_eq!(inspect(path, &source)?.len(), 1, "{source}");
        let numbered = format!(
            "fn fixture() {{ fs::create_dir(format!(\"{{}}{{}}\", {argument}, NEXT.fetch_add(1, Ordering::Relaxed)))?; }}"
        );
        assert!(inspect(path, &numbered)?.is_empty(), "{numbered}");
    }
    Ok(())
}

#[test]
fn a_clock_reading_in_several_steps_names_no_test_directory() -> Result<(), syn::Error> {
    let path = Path::new("xtask/tests/cli.rs");
    for steps in [
        "let elapsed = now.duration_since(UNIX_EPOCH)?; let stamp = elapsed.as_nanos();",
        "let stamp = now.duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos())?;",
        "let stamp = match now.duration_since(UNIX_EPOCH) { Ok(elapsed) => elapsed.as_nanos(), Err(_) => 0 };",
        "let stamp = now.duration_since(UNIX_EPOCH).as_ref().map(Duration::as_nanos)?;",
    ] {
        let source = format!("fn fixture() {{ {steps} fs::create_dir(path(stamp))?; }}");
        assert_eq!(inspect(path, &source)?.len(), 1, "{source}");
    }
    Ok(())
}

#[test]
fn a_numbered_or_retried_test_directory_may_show_the_time() -> Result<(), syn::Error> {
    for (path, source) in [
        (
            "xtask/tests/fixtures/directory.rs",
            format!("fn reserve() {{ {CLOCK_NAME} let next = NEXT.fetch_add(1, Ordering::Relaxed); }}"),
        ),
        (
            "xtask/tests/cli.rs",
            format!("fn reserve() {{ {CLOCK_NAME} match made {{ Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {{}} }} }}"),
        ),
        (
            "xtask/tests/cli.rs",
            "fn measured() { let nanoseconds = started.elapsed().as_nanos(); }".to_owned(),
        ),
        (
            "xtask/src/runner.rs",
            format!("fn reserve() {{ {CLOCK_NAME} }}"),
        ),
    ] {
        assert!(inspect(Path::new(path), &source)?.is_empty(), "{source}");
    }
    Ok(())
}

#[test]
fn applied_clocks_and_aliases_do_not_hide_real_waits() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/src/relay_tests/driver.rs");
    for source in [
        "async fn read() { if false { tokio::time::pause(); } tokio::time::sleep(delay).await; }",
        "async fn read() { let unused = tokio::time::pause; tokio::time::sleep(delay).await; }",
        "async fn read() { let unused = tokio::time::advance(delay); tokio::time::sleep(delay).await; }",
        "async fn read() { guard(delay, read()).await; } use tokio::time::timeout as guard;",
        "#[tokio::test(start_paused = true)] async fn read() { tokio::time::timeout(delay, read()).await; }",
    ] {
        assert!(!inspect(path, source)?.is_empty(), "{source}");
    }
    Ok(())
}

#[test]
fn a_bounded_socket_wait_needs_a_running_clock() -> Result<(), syn::Error> {
    let path = Path::new("crates/server/src/relay_tests/driver.rs");
    for wait in [
        "Wait::Ready.bounded(peer.recv_from(&mut bytes)).await;",
        "Wait::Ready.bounded(listener.accept()).await;",
        "Wait::Ready.bounded(TcpStream::connect(address)).await;",
        "Wait::Ready.bounded(async { peer.data().recv_from(&mut bytes).await }).await;",
    ] {
        let paused = format!("#[tokio::test(start_paused = true)] async fn read() {{ {wait} }}");
        assert!(!inspect(path, &paused)?.is_empty(), "{wait}");
        let stopped = format!("async fn read() {{ tokio::time::pause(); {wait} }}");
        assert!(!inspect(path, &stopped)?.is_empty(), "{wait}");
        let resumed = format!("#[tokio::test(start_paused = true)] async fn read() {{ tokio::time::resume(); {wait} }}");
        assert!(inspect(path, &resumed)?.is_empty(), "{wait}");
    }
    let inside = "#[tokio::test(start_paused = true)] async fn read() { listener.accept().await; Wait::Ready.bounded(events.recv()).await; }";
    assert!(inspect(path, inside)?.is_empty());
    Ok(())
}
