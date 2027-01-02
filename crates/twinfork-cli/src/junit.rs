use anyhow::{Context, Result};
use serde_json::Value;
use std::{fmt::Write, path::Path};
use twinfork_core::atomic;

pub fn write(path: &Path, command: &str, report: &Value) -> Result<()> {
    // atomic needs a parent directory even for a bare filename.
    atomic(
        &std::path::absolute(path)?,
        render(command, report)?.as_bytes(),
    )
    .with_context(|| format!("Writing JUnit report {}", path.display()))
}

fn render(command: &str, report: &Value) -> Result<String> {
    let findings = report["findings"].as_array().context("Missing findings")?;
    let baseline = report["baseline_findings"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let failures = findings.len() + baseline.len();
    let uncovered = failures == 0 && report["ok"] == false;
    let suite = match report["fork"].as_str() {
        Some(fork) => format!("{command} {}", escape(fork)),
        None => format!(
            "{command} {} {}",
            escape(report["base"].as_str().context("Missing base")?),
            escape(report["head"].as_str().context("Missing head")?)
        ),
    };
    let mut xml = format!(
        "<testsuite name=\"TwinFork {suite}\" tests=\"{}\" failures=\"{failures}\" errors=\"{}\">\n",
        failures.max(1),
        usize::from(uncovered)
    );
    if uncovered {
        let warning = escape(report["warning"].as_str().unwrap_or("No runtime coverage"));
        writeln!(
            xml,
            r#"  <testcase classname="TwinFork" name="{suite}"><error message="{warning}"/></testcase>"#
        )?;
    } else if failures == 0 {
        writeln!(xml, r#"  <testcase classname="TwinFork" name="{suite}"/>"#)?;
    }

    for (side, issues) in [("result", findings.as_slice()), ("baseline", baseline)] {
        for (i, issue) in issues.iter().enumerate() {
            let field = |key: &str| {
                issue[key]
                    .as_str()
                    .map(escape)
                    .with_context(|| format!("Missing finding {key}"))
            };
            let code = field("code")?;
            let file = field("file")?;
            let line = issue["line"].as_u64().context("Missing finding line")?;
            let message = field("message")?;
            // CI readers can drop cases with duplicate names, even across suites.
            let name = format!("{suite} {side} {}: {code} at {file}:{line}", i + 1);
            writeln!(
                xml,
                r#"  <testcase classname="TwinFork.{side}" name="{name}" file="{file}" line="{line}">"#
            )?;
            writeln!(
                xml,
                r#"    <failure type="{code}" message="{message}">{file}:{line}: {code}: {message}</failure>"#
            )?;
            xml.push_str("  </testcase>\n");
        }
    }
    xml.push_str("</testsuite>\n");
    Ok(xml)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Preserve whitespace across XML attribute normalization.
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            // XML 1.0 forbids these even in character references.
            '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn escapes_xml_and_replaces_illegal_characters() {
        assert_eq!(
            escape("<&>\"'\t\r\n\0\u{b}\u{1f}\u{fffe}\u{ffff}🦀"),
            "&lt;&amp;&gt;&quot;&apos;&#9;&#13;&#10;\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}🦀"
        );
    }

    #[test]
    fn no_coverage_is_not_a_pass() {
        let xml = render(
            "verify",
            &json!({"fork":"base","ok":false, "findings":[], "warning":"No <steps>"}),
        )
        .unwrap();
        assert!(xml.contains("tests=\"1\" failures=\"0\" errors=\"1\""));
        assert!(xml.contains("<error message=\"No &lt;steps&gt;\"/>"));
    }
}
