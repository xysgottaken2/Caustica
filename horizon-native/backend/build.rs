// SPDX-License-Identifier: LGPL-3.0-or-later

use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let mut rust = String::new();
    for (vendor, table) in [
        ("ngx", "Ngx"),
        ("fsr", "Fsr"),
        ("xess", "Xess"),
        ("nrd", "Nrd"),
    ] {
        let path = format!("../../native/{vendor}_shim/{vendor}_shim.cpp");
        println!("cargo:rerun-if-changed={path}");
        let source = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        let marker = format!("{}_SHIM_EXPORT ", vendor.to_ascii_uppercase());
        let mut functions = Vec::new();
        for signature in source
            .split_inclusive('\n')
            .scan(0, |offset, line| {
                let start = *offset;
                *offset += line.len();
                Some(&source[start..])
            })
            .filter_map(|line| line.strip_prefix(&marker))
        {
            let (prefix, body) = signature.split_once('(').expect("C export function");
            let (result, name) = prefix
                .trim()
                .rsplit_once(' ')
                .expect("C export result and name");
            let parameters = body.split_once(')').expect("C export parameters").0;
            let parameters: Vec<_> = parameters
                .split(',')
                .map(str::trim)
                .filter(|arg| !arg.is_empty())
                .map(|arg| {
                    let name_start = arg
                        .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                        .expect("named C parameter")
                        + 1;
                    format!("{}: {}", &arg[name_start..], rust_type(&arg[..name_start]))
                })
                .collect();
            let field = name
                .strip_prefix(&format!("{vendor}shim_"))
                .expect("C export namespace");
            functions.push((name, field, parameters.join(", "), rust_type(result)));
        }
        assert!(!functions.is_empty(), "no vendor symbols in {path}");
        // Retain the C parameter names when comparing these declarations to the shim exports.
        writeln!(
            rust,
            "#[allow(non_snake_case)]\npub struct {table} {{\n    _library: Library,"
        )
        .unwrap();
        for (_, field, parameters, result) in &functions {
            writeln!(
                rust,
                "    pub {field}: unsafe extern \"C\" fn({parameters}) -> {result},"
            )
            .unwrap();
        }
        writeln!(rust, "}}\nimpl {table} {{").unwrap();
        rust.push_str("    /// Load this shim from its explicit location.\n    ///\n    /// # Safety\n    /// The path must identify a trusted build of the original Caustica shim,\n    /// with the same ABI as the source used to build these bindings. Release\n    /// all SDK state and GPU work that uses it before dropping the table.\n");
        rust.push_str("    pub unsafe fn load(path: &Path) -> Result<Self, libloading::Error> {\n        let library = unsafe { Library::new(path) }?;\n        Ok(Self {\n");
        for (name, field, _, _) in &functions {
            writeln!(
                rust,
                "            {field}: unsafe {{ *library.get(b\"{name}\\0\")? }},"
            )
            .unwrap();
        }
        rust.push_str("            _library: library,\n        })\n    }\n}\n");
    }
    fs::write(output.join("vendor.rs"), rust).expect("write vendor bindings");
}

fn rust_type(ty: &str) -> String {
    let ty = ty.trim();
    if let Some(pointee) = ty.strip_suffix('*') {
        let pointee = pointee.trim();
        let (qualifier, pointee) = pointee
            .strip_prefix("const ")
            .map_or(("mut", pointee), |base| ("const", base));
        let rust = if pointee == "void" {
            "c_void".into()
        } else {
            rust_type(pointee)
        };
        return format!("*{qualifier} {rust}");
    }
    if let Some(vulkan) = ty.strip_prefix("Vk") {
        return format!("vk::{vulkan}");
    }
    match ty {
        "int" => "i32",
        "unsigned int" => "u32",
        "unsigned long long" => "u64",
        "float" => "f32",
        "char" => "std::ffi::c_char",
        "wchar_t" => "WideChar",
        "void" => "()",
        _ => panic!("unsupported C export type {ty}"),
    }
    .into()
}
