//! The TOML content is the verbatim text of the PHP site.
//!
//! Two checks: every entry renders to markup that appears byte-for-byte in the production HTML captured from the
//! PHP site (`docs/rewrite/reference/`, whitespace collapsed by Latte `|strip`), and a distinctive phrase per entry
//! taken from the Latte templates (`app/templates/Homepage/{resume,talks}.latte`) is present in that entry.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use kozak_in::content::{Content, TalkMedia};

const RESUME_HTML: &str = include_str!("../docs/rewrite/reference/resume.html");
const TALKS_HTML: &str = include_str!("../docs/rewrite/reference/talks.html");

/// Asset base URL of the PHP site (`$basePath`).
const PHP_BASE: &str = "https://static.kozak.in/static/kozak-in/public/";

fn assert_in(haystack: &str, needle: &str) {
    assert!(
        haystack.contains(needle),
        "not found in the production HTML:\n{needle}"
    );
}

#[test]
fn jobs_match_production_markup() {
    let content = Content::load().unwrap();
    for job in &content.jobs {
        assert_in(
            RESUME_HTML,
            &format!(
                "<div class=\"exp\"><div class=\"media-left\"><span class=\"sun\">{}</span></div>\
                 <div class=\"media-body\"><div class=\"company-logo\"><img src=\"{PHP_BASE}{}\" alt=\"{}\"></div>\
                 <h6>{}</h6><p>{}</p><p>{}</p><p class=\"margin-top-10\">{}</p></div></div>",
                job.period,
                job.logo,
                job.logo_alt,
                job.title,
                job.company,
                job.location,
                job.description_html
            ),
        );
    }
}

#[test]
fn schools_match_production_markup() {
    let content = Content::load().unwrap();
    for school in &content.schools {
        let mut html = format!(
            "<div class=\"exp\"><div class=\"media-left\"><span class=\"sun\">{}</span></div>\
             <div class=\"media-body\"><h6>{}</h6>",
            school.period, school.title
        );
        if let Some(faculty) = &school.faculty {
            html.push_str(&format!("<p>{faculty}</p>"));
        }
        html.push_str(&format!("<p>{}</p>", school.school));
        if let (Some(url), Some(label)) = (&school.thesis_url, &school.thesis_label) {
            html.push_str(&format!(
                "<p class=\"margin-top-10\"><a target=\"_blank\" href=\"{url}\"><span class=\"diploma\">\
                 <i class=\"fa fa-graduation-cap\"></i> {label}</span></a></p>"
            ));
        }
        html.push_str("</div></div>");
        assert_in(RESUME_HTML, &html);
    }
}

#[test]
fn skills_match_production_markup() {
    let content = Content::load().unwrap();
    for skill in &content.skills {
        let gif = if skill.gif_is_external() {
            skill.gif.clone()
        } else {
            format!("{PHP_BASE}{}", skill.gif)
        };
        assert_in(
            RESUME_HTML,
            &format!(
                "<a data-toggle=\"collapse\" href=\"#{id}\" class=\"collapsed\">{name}</a></h4></div></div>\
                 <div class=\"col-sm-8\"><p>{desc}</p><div id=\"{id}\" class=\"panel-collapse collapse\">\
                 <div class=\"panel-body\"><p><img class=\"skill-gif\" src=\"{gif}\" alt=\"{name} gif\"></p>",
                id = skill.id(),
                name = skill.name,
                desc = skill.description_html,
            ),
        );
    }
    let tags = |list: &[String]| {
        list.iter()
            .map(|tag| format!("<a href=\"#.\">{tag}</a>"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_in(
        RESUME_HTML,
        &format!(
            "<h6>Other technologies / techniques / buzzwords</h6>{}</div>",
            tags(&content.other_skills)
        ),
    );
    assert_in(
        RESUME_HTML,
        &format!(
            "<h6>Less used</h6>{}</div>",
            tags(&content.less_used_skills)
        ),
    );
}

#[test]
fn projects_match_production_markup() {
    let content = Content::load().unwrap();
    for project in &content.projects {
        assert_in(
            RESUME_HTML,
            &format!(
                "<div class=\"exp\"><div class=\"media-left\"><span class=\"sun\">{}</span></div>\
                 <div class=\"media-body\"><div class=\"company-logo\"><img src=\"{PHP_BASE}{}\" alt=\"{}\"></div>\
                 <h6>{}</h6><p>{}</p><p class=\"margin-top-10\">{}</p></div></div>",
                project.period,
                project.logo,
                project.logo_alt,
                project.title,
                project.location,
                project.description_html
            ),
        );
    }
}

#[test]
fn talks_match_production_markup() {
    let content = Content::load().unwrap();
    // Every talk, in order, as one string: also checks there are no talks missing in between.
    let mut all = String::new();
    for talk in &content.talks {
        all.push_str("<article>");
        match talk.media().unwrap() {
            TalkMedia::YouTube { id } => all.push_str(&format!(
                "<div class=\"embed-responsive embed-responsive-16by9\"><iframe class=\"embed-responsive-item\" \
                 src=\"https://www.youtube.com/embed/{id}\" allow=\"accelerometer; autoplay; encrypted-media; \
                 gyroscope; picture-in-picture\" allowfullscreen></iframe></div>"
            )),
            TalkMedia::Image { src, alt } => all.push_str(&format!(
                "<img class=\"img-responsive\" src=\"{PHP_BASE}{src}\" alt=\"{alt}\">"
            )),
        }
        all.push_str(&format!(
            "<div class=\"post-info\"><div class=\"post-in\"><div class=\"extra\"><span>\
             <i class=\"icon-calendar\"></i>{}</span> <span class=\"margin-left-15\"><i class=\"icon-bubbles\"></i> \
             {}</span></div><h6 class=\"tittle-post\">{}</h6><p>{}",
            talk.date, talk.venue, talk.title, talk.description_html
        ));
        if talk.ai_generated {
            all.push_str(&format!(
                " <img width=\"16px\" src=\"{PHP_BASE}images/gpt.webp\" alt=\"Generated by AI\" \
                 title=\"Generated by AI\" class=\"gpt-icon\" />"
            ));
        }
        all.push_str("</p>");
        for link in &talk.links {
            match &link.extra_class {
                Some(class) => all.push_str(&format!("<p class=\"{class}\">")),
                None => all.push_str("<p>"),
            }
            all.push_str(&format!(
                "<a target=\"_blank\" href=\"{}\"><span class=\"diploma\"><i class=\"fa {}\"></i> {}</span></a></p>",
                link.url, link.icon, link.label
            ));
        }
        all.push_str("</div></div></article>");
    }
    assert_in(TALKS_HTML, &all);
}

/// One distinctive phrase per entry, copied from the Latte templates.
#[test]
fn spot_check_phrases_from_the_latte_templates() {
    let content = Content::load().unwrap();

    let jobs = [
        "850&nbsp;brands",
        "SkyShowtime which was introduced in 2023.",
        "launched in South Africa",
        "slo-exporter",
        "e&#8209;commerce companies",
        "open/click/bounce",
        "Currys",
        "e-shop owners",
    ];
    assert_eq!(content.jobs.len(), jobs.len());
    for (job, phrase) in content.jobs.iter().zip(jobs) {
        assert!(
            job.description_html.contains(phrase),
            "{}: {phrase}",
            job.title
        );
    }

    let schools = [
        "Master degree",
        "Bachelor degree",
        "André Citroën seconday school",
    ];
    assert_eq!(content.schools.len(), schools.len());
    for (school, phrase) in content.schools.iter().zip(schools) {
        assert!(
            school.title.contains(phrase) || school.school.contains(phrase),
            "{phrase}"
        );
    }

    let skills = [
        "self healing",
        "Kingpin",
        "jQuery!",
        "php-src",
        "Jsonnet",
        "docker-compose",
        "Rancher 2",
        "Claude Code",
        "query optimization",
        "Bitbucket",
        "TravisCI",
        "security testing.",
        "Package management",
        "Route53",
        "Memorycache",
        "Droplets",
        "Opsgenie",
        "XMLRPC",
        "RabbitMQ",
        "Punk!",
        "Phabricator",
    ];
    assert_eq!(content.skills.len(), skills.len());
    for (skill, phrase) in content.skills.iter().zip(skills) {
        assert!(
            skill.description_html.contains(phrase),
            "{}: {phrase}",
            skill.name
        );
    }
    assert!(
        content
            .other_skills
            .contains(&"XML, XSD, DTD, XSLT".to_owned())
    );
    assert!(
        content
            .less_used_skills
            .contains(&"Final Cut Pro".to_owned())
    );

    assert!(content.projects[0].description_html.contains("bussnies"));

    let talks = [
        "\"five nines.\"",
        "last not least",
        "ticking bomb",
        "APM integration",
        "PCNTL",
        "<a href=\"https://pehapkari.cz/\">pehapkari.cz</a>",
    ];
    assert_eq!(content.talks.len(), talks.len());
    for (talk, phrase) in content.talks.iter().zip(talks) {
        assert!(
            talk.description_html.contains(phrase),
            "{}: {phrase}",
            talk.title
        );
    }
}
