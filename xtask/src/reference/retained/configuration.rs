use super::{files, ReferenceNativeContext};
use crate::{
    reference::{
        commands::{combine, read, write},
        copy_configuration, ReferenceRunner,
    },
    server_distribution::ServerRuntimeConfig,
};
use std::{
    fs, io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

impl ReferenceNativeContext {
    pub(super) fn check_configuration(&self, native: &Path, captured: &Path) -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let root = fs::canonicalize(std::env::temp_dir())?.join(format!(
            "rusterisk-reference-configuration-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let operation = (|| {
            let fixture = captured.join("tests/interop/asterisk");
            let cases = root.join("cases");
            ReferenceRunner::prepare_configuration(&fixture, &cases)?;
            let initial = native.join("reference-comparisons/initial-configuration");
            files::compare(&cases, &initial)?;
            let actual = native.join("case-configuration");
            files::compare(&initial, &actual)?;
            let sipp = root.join("sipp");
            copy_configuration(&fixture, &sipp)?;
            fs::create_dir(sipp.join("sounds"))?;
            write(
                &sipp.join("sipp-registration.xml"),
                &read(
                    &captured.join("tests/interop/sipp/registration.xml"),
                    65_536,
                )?,
            )?;
            files::compare(&sipp, &native.join("sipp/asterisk"))?;
            let context = &self.sipp.run;
            let expected = ServerRuntimeConfig::for_registration_comparison(
                context.http,
                context.sip.port(),
                |path| read(&captured.join(path), 65_536),
            )?;
            let runtime = root.join("runtime");
            fs::create_dir(&runtime)?;
            for (path, bytes) in expected.files() {
                let path = runtime.join(path);
                fs::create_dir_all(path.parent().ok_or_else(|| {
                    io::Error::other("reference runtime configuration has no parent")
                })?)?;
                write(&path, bytes)?;
            }
            files::compare(&runtime.join("config"), &native.join("sipp/native/config"))
        })();
        combine(
            operation,
            fs::remove_dir_all(root),
            "reference configuration validation cleanup",
        )
    }
}
