use base64::{engine::general_purpose::STANDARD as B64, Engine};
use minisign::{sign, verify, KeyPair, PublicKey, PublicKeyBox, SecretKey, SecretKeyBox};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

fn main() {
    if run().is_err() {
        eprintln!("Signing key operation failed.");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    let key = Path::new(&args[2]);
    let public = Path::new(&args[3]);
    let mut password = String::new();
    std::io::stdin().read_line(&mut password)?;
    let password = password.trim().to_owned();
    if password.len() < 32 {
        return Err("password".into());
    }
    if args[1] == "create" {
        let pair = KeyPair::generate_encrypted_keypair(Some(password))?;
        fs::File::create_new(key)?
            .write_all(B64.encode(pair.sk.to_box(None)?.into_string()).as_bytes())?;
        fs::File::create_new(public)?
            .write_all(B64.encode(pair.pk.to_box()?.into_string()).as_bytes())?;
        return Ok(());
    }
    let decode = |p: &Path| -> Result<String, Box<dyn std::error::Error>> {
        Ok(String::from_utf8(
            B64.decode(fs::read_to_string(p)?.trim())?,
        )?)
    };
    let pk = PublicKey::from_box(PublicKeyBox::from_string(&decode(public)?)?)?;
    let sk = SecretKey::from_box(SecretKeyBox::from_string(&decode(key)?)?, Some(password))?;
    let bytes = if args[1] == "sign" {
        fs::read(&args[4])?
    } else {
        b"huebeat backup test".to_vec()
    };
    let comment = if args[1] == "sign" {
        format!("huebeat\tversion:{}", args[6].to_str().ok_or("version")?)
    } else {
        "backup test".into()
    };
    let signature = sign(Some(&pk), &sk, &bytes[..], Some(&comment), None)?;
    verify(&pk, &signature, Cursor::new(bytes), true, false, false)?;
    if args[1] == "sign" {
        fs::write(&args[5], B64.encode(signature.to_string()))?;
    }
    Ok(())
}
