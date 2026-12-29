//! A v1 source ID does not identify a server or an account. Its file can
//! explain a repeated transcript but cannot prove a part exists here.
use crate::{adapters::Homes, error::Result, profile::var};
use regress::Regex;
use std::{fs, path::PathBuf};

pub(super) const NOTICE: &str = "V1 save found: this first v2 save starts at the beginning of the local log. Earlier messages may appear twice.";

fn old_setting(homes: &Homes) -> Option<PathBuf> {
    let path =
        var("AGENT_SKILLS_ENV").unwrap_or_else(|| homes.home.join(".config/agent-skills/env"));
    let settings = fs::read_to_string(path).ok()?;
    // Read just this setting. Never execute the file or select its old profile.
    let value = settings.lines().rev().find_map(|line| {
        let line = line.trim_start();
        let (key, value) = line
            .strip_prefix("export ")
            .unwrap_or(line)
            .split_once('=')?;
        (key.trim() == "FAST_SAVE_STATE_DIR").then_some(value.trim())
    })?;
    let value = match value.chars().next()? {
        quote @ ('\'' | '"' | '`') => value[1..].split(quote).next()?,
        _ => value.split('#').next()?.trim(),
    };
    let variable = Regex::new(r"\$(?:\{(\w+)\}|(\w+))").unwrap();
    let expanded = variable.replace_all_with(value, |m| {
        let key = &value[m.group(1).or_else(|| m.group(2)).unwrap()];
        std::env::var(key).unwrap_or_default()
    });
    (!expanded.is_empty()).then(|| PathBuf::from(expanded))
}

pub(super) fn exists(session: &str) -> Result<bool> {
    let homes = Homes::from_env()?;
    let dir = var("FAST_SAVE_STATE_DIR")
        .or_else(|| old_setting(&homes))
        .unwrap_or_else(|| {
            var("XDG_STATE_HOME")
                .unwrap_or_else(|| homes.home.join(".local/state"))
                .join("fast-save")
        });
    let dir = match dir.strip_prefix("~") {
        Ok(rest) => homes.home.join(rest),
        Err(_) => dir,
    };
    Ok(dir.join(format!("{session}.json")).is_file())
}
