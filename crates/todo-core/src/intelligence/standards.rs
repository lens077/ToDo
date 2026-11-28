//! Phase 1F Standards & Alignment core.
//!
//! Standards are proposals, never writes. They are derived deterministically from
//! the explicit Type Profile and are intended to be reviewed by a human before a
//! confirmed `LockedRawWriter` write or an explicit agent instruction update.

use serde::{Deserialize, Serialize};

use crate::{sha256_hex, DerivedFrom, ProjectKind, Result, TypeProfile};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StandardProposal {
    /// Repository-relative target. No write is performed by this module.
    pub target_path: String,
    pub content: String,
    /// Canonical SHA-256 of the proposed content.
    pub digest: String,
    pub rationale: String,
}

impl StandardProposal {
    fn new(target_path: impl Into<String>, content: String, rationale: impl Into<String>) -> Self {
        let digest = format!("sha256:{}", sha256_hex(content.as_bytes()));
        Self {
            target_path: target_path.into(),
            content,
            digest,
            rationale: rationale.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcceptanceRuleProposal {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StandardsBundle {
    pub profile: TypeProfile,
    pub agents_md: StandardProposal,
    pub skills: Vec<StandardProposal>,
    pub acceptance_rules: Vec<AcceptanceRuleProposal>,
}

impl StandardsBundle {
    pub fn validate(&self) -> Result<()> {
        if self.agents_md.target_path.is_empty() || self.agents_md.content.is_empty() {
            return Err(alignment_error("standards", "AGENTS.md proposal is empty"));
        }
        for proposal in std::iter::once(&self.agents_md).chain(self.skills.iter()) {
            if !proposal.target_path.starts_with(".agents/") && proposal.target_path != "AGENTS.md"
            {
                return Err(alignment_error(
                    "standards",
                    format!("unsafe proposal target `{}`", proposal.target_path),
                ));
            }
            if proposal.content.len() > 512 * 1024 {
                return Err(alignment_error(
                    "standards",
                    format!("proposal `{}` exceeds 512 KiB", proposal.target_path),
                ));
            }
        }
        if self.acceptance_rules.is_empty() {
            return Err(alignment_error("standards", "acceptance rules are empty"));
        }
        Ok(())
    }
}

/// Builds deterministic proposals from the explicit profile. A missing profile
/// (`other` + scan) produces only a conservative, clearly marked bundle.
pub fn build_standards_bundle(profile: &TypeProfile) -> Result<StandardsBundle> {
    let kind = ProfileFacts::for_kind(profile.kind);
    let mut agents = String::new();
    agents.push_str("# Agent Instructions — Project Intelligence Proposal\n\n");
    agents.push_str(
        "> 本文件是提案，尚未写入 AGENTS.md；必须经 Diff、用户确认后由 LockedRawWriter 写入。\n\n",
    );
    agents.push_str(&format!(
        "- 项目类型：`{}`（{}）\n- Profile 来源：`{}`；configured={}\n\n",
        profile.kind.as_str(),
        if profile.detail.is_empty() {
            "无 detail"
        } else {
            profile.detail.as_str()
        },
        match profile.derived_from {
            DerivedFrom::User => "user",
            DerivedFrom::Scan => "scan",
        },
        profile.configured
    ));
    agents.push_str("## 必须遵守\n\n");
    for constraint in kind.constraints {
        agents.push_str(&format!("- {constraint}\n"));
    }
    agents.push_str("\n## 禁用\n\n");
    for prohibition in kind.prohibitions {
        agents.push_str(&format!("- {prohibition}\n"));
    }
    agents.push_str("\n## 验证\n\n");
    agents.push_str("- 交付前运行仓库声明的快速门禁；失败不得声称完成。\n");
    agents.push_str("- 证据必须引用可验证的文件/行/引文；不得用自述替代。\n");
    let agents_md = StandardProposal::new(
        "AGENTS.md",
        agents,
        "由 Type Profile 确定性生成；未写入权威文件",
    );

    let skill_id = format!("project-intelligence-{}", profile.kind.as_str());
    let skill_content = format!(
        "---\nname: {skill_id}\ndescription: {}\n---\n\n# {}\n\n{}\n",
        kind.skill_description, kind.skill_title, kind.skill_body
    );
    let skills = vec![StandardProposal::new(
        format!(".agents/skills/{skill_id}/SKILL.md"),
        skill_content,
        "按项目类型建议的 Agent Skill；仅提案，不安装",
    )];

    let acceptance_rules = vec![
        AcceptanceRuleProposal {
            id: "AC001".into(),
            title: "仓库快速门禁通过".into(),
            severity: "error".into(),
            rationale: "完成声明必须有可重复的本地验证".into(),
        },
        AcceptanceRuleProposal {
            id: format!("AC002-{}", profile.kind.as_str()),
            title: kind.rule_title.into(),
            severity: "warning".into(),
            rationale: kind.rule_rationale.into(),
        },
    ];

    let bundle = StandardsBundle {
        profile: profile.clone(),
        agents_md,
        skills,
        acceptance_rules,
    };
    bundle.validate()?;
    Ok(bundle)
}

struct ProfileFacts {
    constraints: &'static [&'static str],
    prohibitions: &'static [&'static str],
    skill_description: &'static str,
    skill_title: &'static str,
    skill_body: &'static str,
    rule_title: &'static str,
    rule_rationale: &'static str,
}

impl ProfileFacts {
    fn for_kind(kind: ProjectKind) -> Self {
        match kind {
            ProjectKind::Web => Self {
                constraints: &[
                    "改动必须可在浏览器语义下验证；不引入未声明的服务端依赖。",
                    "提交前运行前端构建与静态站构建。",
                    "UI 变更需覆盖键盘可达性与空/错误状态。",
                ],
                prohibitions: &[
                    "不得把仅本机可运行的脚本当作部署验证。",
                    "不得静默跳过 TypeScript/构建错误。",
                ],
                skill_description: "Web 项目的构建、浏览器验证与可访问性约束。",
                skill_title: "Web Project Standards",
                skill_body: "优先验证构建产物与浏览器行为；记录无法执行的验证。",
                rule_title: "Web 构建与可访问性检查",
                rule_rationale: "Web 交付的最小可验证面是构建与浏览器行为。",
            },
            ProjectKind::Desktop => Self {
                constraints: &[
                    "遵守仓库声明的 Tauri / 平台构建矩阵，不扩展未批准架构。",
                    "前端、Rust 命令与 capabilities 变更需一起验证。",
                    "安装包变更必须验证签名/打包路径。",
                ],
                prohibitions: &[
                    "不得新增未批准的 CPU 架构或安装格式。",
                    "不得绕过 capability/ACL 直接暴露 IPC。",
                ],
                skill_description: "桌面应用的 Tauri、平台矩阵与 IPC 权限约束。",
                skill_title: "Desktop Project Standards",
                skill_body: "先验证构建目标与 capability，再验证 UI 行为。",
                rule_title: "桌面构建矩阵与 IPC 权限检查",
                rule_rationale: "桌面交付必须与发布的架构/格式白名单一致。",
            },
            ProjectKind::Backend => Self {
                constraints: &[
                    "API/数据库变更必须可迁移、可回滚，并有契约测试。",
                    "不得在请求路径引入无界同步阻塞。",
                    "错误必须结构化，禁止只返回字符串。",
                ],
                prohibitions: &["不得提交无迁移路径的 schema 变更。"],
                skill_description: "后端 API、迁移与可观测性约束。",
                skill_title: "Backend Project Standards",
                skill_body: "先验证契约与迁移，再验证运行时错误语义。",
                rule_title: "API 契约与迁移检查",
                rule_rationale: "后端回归成本最高的是契约与迁移漂移。",
            },
            ProjectKind::Library => Self {
                constraints: &[
                    "公共 API 变更必须说明兼容性；不得无声破坏。",
                    "新增依赖需说明体积/许可证/运行时影响。",
                    "测试必须覆盖最小版本与目标平台。",
                ],
                prohibitions: &["不得用内部重构冒充公共 API 语义变更。"],
                skill_description: "库的公共 API、依赖与兼容性约束。",
                skill_title: "Library Project Standards",
                skill_body: "先验证公共 API 兼容性，再验证依赖成本。",
                rule_title: "公共 API 与依赖兼容检查",
                rule_rationale: "库的破坏性变更会放大到所有下游。",
            },
            ProjectKind::Infra => Self {
                constraints: &[
                    "变更必须有 dry-run 或等价预演。",
                    "必须声明回滚路径与影响范围。",
                    "不得把未验证的脚本直接用于生产。",
                ],
                prohibitions: &["不得在无备份/回滚的情况下改权威配置。"],
                skill_description: "基础设施变更的预演、回滚与权限约束。",
                skill_title: "Infra Project Standards",
                skill_body: "先验证 dry-run，再验证回滚与最小权限。",
                rule_title: "基础设施 dry-run 与回滚检查",
                rule_rationale: "基础设施的错误代价不可逆。",
            },
            ProjectKind::Game => Self {
                constraints: &[
                    "构建与资源必须可重复；不得依赖未版本化的本地资产。",
                    "性能/帧率变更需有可比较的基线。",
                    "输入、存档与网络协议变更需兼容性说明。",
                ],
                prohibitions: &["不得提交不可重复的资源构建步骤。"],
                skill_description: "游戏项目的可重复构建、性能与兼容性约束。",
                skill_title: "Game Project Standards",
                skill_body: "先验证可重复构建，再验证性能基线。",
                rule_title: "游戏构建可重复性与性能 baseline",
                rule_rationale: "资产/性能漂移是最常见的回归源。",
            },
            ProjectKind::Other => Self {
                constraints: &[
                    "先确认项目类型与验证入口；不得猜测框架。",
                    "任何写入前展示 Diff 并获得确认。",
                    "无法验证的结论标记 unknown，不伪造通过。",
                ],
                prohibitions: &["不得按目录名推断项目类型后直接写入规范。"],
                skill_description: "未配置类型时的保守项目约束。",
                skill_title: "Conservative Project Standards",
                skill_body: "先补 acceptance profile，再生成更具体的规范。",
                rule_title: "项目类型与验证入口检查",
                rule_rationale: "未知类型下具体规范没有可靠依据。",
            },
        }
    }
}

fn alignment_error(path: impl Into<String>, message: impl Into<String>) -> crate::Error {
    crate::Error::InvalidConfiguration {
        path: std::path::PathBuf::from(path.into()),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(kind: ProjectKind, configured: bool) -> TypeProfile {
        TypeProfile {
            kind,
            detail: "detail".into(),
            derived_from: if configured {
                DerivedFrom::User
            } else {
                DerivedFrom::Scan
            },
            configured,
        }
    }

    #[test]
    fn bundle_is_deterministic_and_targets_are_proposals() {
        let bundle = build_standards_bundle(&profile(ProjectKind::Web, true)).unwrap();
        bundle.validate().unwrap();
        assert_eq!(bundle.agents_md.target_path, "AGENTS.md");
        assert!(bundle.agents_md.content.contains("提案"));
        assert!(bundle.agents_md.content.contains("web"));
        assert!(bundle.skills[0].target_path.starts_with(".agents/skills/"));
        assert!(bundle.agents_md.digest.starts_with("sha256:"));
        assert_eq!(bundle.acceptance_rules.len(), 2);

        let again = build_standards_bundle(&profile(ProjectKind::Web, true)).unwrap();
        assert_eq!(bundle, again);
    }

    #[test]
    fn other_profile_is_conservative_and_unsafe_targets_are_rejected() {
        let bundle = build_standards_bundle(&profile(ProjectKind::Other, false)).unwrap();
        assert!(bundle.agents_md.content.contains("不得猜测框架"));
        assert!(bundle.agents_md.content.contains("configured=false"));

        let mut unsafe_bundle = bundle;
        unsafe_bundle.agents_md.target_path = "../AGENTS.md".into();
        assert!(unsafe_bundle.validate().is_err());
    }
}
