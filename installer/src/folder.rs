//! La cartella del programma può essere modificata solo dall'utente, dagli amministratori e da Windows:
//! fuori dal profilo, per esempio in D:\, di solito possono scriverci tutti gli account del PC.
use std::{fs, io, os::windows::ffi::OsStrExt, path::Path, ptr::{null, null_mut}};
use windows_sys::{core::PWSTR, Win32::{
    Foundation::{CloseHandle, HANDLE, LocalFree},
    Security::{Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW},
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser},
    Storage::FileSystem::CreateDirectoryW,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
}};

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Identificativo (SID) dell'utente che sta installando.
fn user() -> io::Result<String> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        // u64: TOKEN_USER contiene puntatori e vuole l'allineamento giusto. Un SID occupa al massimo 68 byte.
        let mut info = [0u64; 16];
        let mut size = 0;
        let ok = GetTokenInformation(token, TokenUser, info.as_mut_ptr().cast(), size_of_val(&info) as u32, &mut size);
        let error = io::Error::last_os_error();
        CloseHandle(token);
        let mut text: PWSTR = null_mut();
        if ok == 0 {
            return Err(error);
        }
        if ConvertSidToStringSidW((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(sid)
    }
}

/// Crea `dir` già protetta oppure, se `existing`, protegge quella che c'è.
fn protect(dir: &Path, existing: bool) -> io::Result<()> {
    let rules = wide(format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})", user()?));
    let path = wide(dir);
    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rules.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = if existing {
            let (mut acl, mut present, mut default): (*mut ACL, i32, i32) = (null_mut(), 0, 0);
            GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut default);
            match SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, null_mut(), null_mut(), acl, null()) {
                0 => Ok(()),
                code => Err(io::Error::from_raw_os_error(code as i32)),
            }
        } else {
            let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
            if CreateDirectoryW(path.as_ptr(), &attributes) == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
        };
        LocalFree(sd);
        result
    }
}

/// Prepara la cartella. `ours`: Opalcast è già installato lì.
pub fn prepare(dir: &Path, ours: bool) -> Result<(), String> {
    let denied = |_| "Non posso scrivere in questa cartella: scegline un'altra.".to_string();
    if ours {
        return protect(dir, true).map_err(denied);
    }
    // Una cartella vuota va ricreata: potrebbe appartenere a un altro account. remove_dir non tocca quelle piene.
    if fs::symlink_metadata(dir).is_ok() {
        fs::remove_dir(dir).map_err(|e| match e.kind() {
            io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotADirectory => format!("{} contiene già altri file: scegli un'altra cartella.", dir.display()),
            _ => denied(e),
        })?;
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(denied)?;
    }
    protect(dir, false).map_err(denied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    fn rules(dir: &Path) -> String {
        String::from_utf8_lossy(&Command::new("icacls").arg(dir).output().unwrap().stdout).into_owned()
    }

    #[test]
    fn only_the_user_can_change_the_folder() {
        let base = env::temp_dir().join(format!("opalcast-test-{:032x}", rand::random::<u128>()));
        fs::create_dir(&base).unwrap();
        // Come la radice di un secondo disco: scrivono tutti gli account (*S-1-1-0 è "Everyone").
        assert!(Command::new("icacls").arg(&base).args(["/grant", "*S-1-1-0:(OI)(CI)M"]).output().unwrap().status.success());
        let dir = base.join("Opalcast");

        fs::create_dir(&dir).unwrap();
        let open = rules(&dir).matches("(M)").count();
        assert!(open > 0, "la prova parte da una cartella aperta a tutti");
        prepare(&dir, false).unwrap();
        fs::write(dir.join("opalcast.exe"), b"x").unwrap();
        for path in [dir.clone(), dir.join("opalcast.exe")] {
            let now = rules(&path);
            assert!(!now.contains("(M)") && now.matches("(F)").count() == 3, "{now}");
        }

        assert!(prepare(&dir, false).unwrap_err().contains("altri file"));
        assert!(dir.join("opalcast.exe").exists());

        // Aggiornamento di una copia installata quando la cartella non era ancora protetta.
        let old = base.join("vecchia");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("opalcast.exe"), b"x").unwrap();
        prepare(&old, true).unwrap();
        for path in [old.clone(), old.join("opalcast.exe")] {
            assert!(!rules(&path).contains("(M)"), "{}", rules(&path));
        }
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn refuses_folders_it_cannot_write() {
        assert!(prepare(Path::new(r"Q:\non\esiste"), false).is_err());
    }
}
