use rusterisk_config::{CallRoute, Config, Destination};
use std::io;

fn numbers() -> Vec<String> {
    (0..4096).map(|index| format!("9{index:04}")).collect()
}

fn settings(numbers: &[String]) -> String {
    let mut source =
        String::from("[extensions.101]\npassword='source'\n[extensions.102]\npassword='target'\n");
    for number in numbers {
        source.push_str(&format!(
            "[[routes]]\nfrom=['101']\nnumber='{number}'\ndestination='102'\n"
        ));
    }
    source
}

#[test]
fn the_full_route_index_preserves_every_authorized_pair_and_rejects_the_next() -> io::Result<()> {
    let mut numbers = numbers();
    let source = settings(&numbers);
    let config = Config::from_toml(&source).map_err(io::Error::other)?;
    let routes = config.phone_routes();
    let local = CallRoute {
        destination: Destination::Local("102".into()),
        delegation: None,
    };
    for number in &numbers {
        assert_eq!(routes.lookup("101", number).as_ref(), Some(&local));
        assert!(routes.lookup("102", number).is_none());
    }
    let offending_from = source.lines().count() + 2;
    numbers.push("99999".into());
    assert!(
        matches!(Config::from_toml(&settings(&numbers)),Err(error) if error.line==offending_from && error.reason.contains("4096"))
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn cpu_ticks(work: impl FnOnce()) -> io::Result<u64> {
    fn read() -> io::Result<u64> {
        let stat = std::fs::read_to_string("/proc/thread-self/stat")?;
        let (_, fields) = stat.rsplit_once(") ").ok_or(io::ErrorKind::InvalidData)?;
        let mut fields = fields.split_whitespace().skip(11);
        let mut ticks = || {
            fields
                .next()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or(io::ErrorKind::InvalidData)
        };
        Ok(ticks()? + ticks()?)
    }
    let start = read()?;
    work();
    read()?
        .checked_sub(start)
        .ok_or(io::ErrorKind::InvalidData.into())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Measures route lookup CPU time on an isolated Linux worker."]
fn the_index_reduces_lookup_cpu_for_4096_numbers() -> io::Result<()> {
    use std::hint::black_box;
    let numbers = numbers();
    let config = Config::from_toml(&settings(&numbers)).map_err(io::Error::other)?;
    let indexed = config.phone_routes();
    let queries: Vec<_> = (0..4096).map(|n| &numbers[n * 253 % 4096]).collect();
    let linear_lookup = |number: &str| {
        numbers
            .iter()
            .find(|candidate| candidate.as_str() == number)
            .map(|_| CallRoute {
                destination: Destination::Local("102".into()),
                delegation: None,
            })
    };
    for query in &queries {
        assert_eq!(linear_lookup(query), indexed.lookup("101", query));
    }
    let mut linear = [0; 5];
    let mut compiled = [0; 5];
    for round in 0..5 {
        linear[round] = cpu_ticks(|| {
            for query in &queries {
                black_box(linear_lookup(black_box(query)));
            }
        })?;
        compiled[round] = cpu_ticks(|| {
            for query in &queries {
                black_box(indexed.lookup("101", black_box(query)));
            }
        })?;
    }
    println!("4096 lookups: linear CPU ticks {linear:?}, indexed CPU ticks {compiled:?}");
    linear.sort_unstable();
    compiled.sort_unstable();
    assert!(compiled[2] < linear[2]);
    Ok(())
}
