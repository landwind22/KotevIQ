//! Department routing by keywords, built from the specification's routing table (plan 2.1).
//!
//! It is the fallback when no model is available, and the check a model's department must pass.
//! A phrase scores one point per word, so "iso 14001" outweighs a lone "safety".

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::org::Department;

use crate::text::{has_phrase, words};

/// What each department receives, as lowercase phrases matched on whole words.
pub const ROUTING: &[(Department, &[&str])] = &[
    (
        Department::QaQc,
        &[
            "quality assurance",
            "quality control",
            "qa qc",
            "qa",
            "qc",
            "quality management",
            "quality plan",
            "iso 9001",
            "inspection and test plan",
            "inspection",
            "itp",
            "audit",
            "audits",
            "non conformance",
            "calibration",
            "ndt",
            "control standards",
            "qualité",
            "assurance qualité",
            "contrôle qualité",
            "plan qualité",
            "essai",
            "essais",
            "contrôle",
            "étalonnage",
            "non conformité",
        ],
    ),
    (
        Department::Hse,
        &[
            "health",
            "safety",
            "environment",
            "environmental",
            "hse",
            "iso 14001",
            "iso 45001",
            "ohsas 18001",
            "ppe",
            "risk assessment",
            "incident",
            "incidents",
            "emergency response",
            "permit to work",
            "waste",
            "lost time",
            "occupational",
            "hazard",
            "hazards",
            "santé",
            "sécurité",
            "hygiène",
            "environnement",
            "environnemental",
            "environnementale",
            "eshs",
            "epi",
            "déchets",
            "urgence",
            "accident",
            "accidents",
            "risques",
            "évaluation des risques",
        ],
    ),
    (
        Department::Finance,
        &[
            "price",
            "prices",
            "pricing",
            "priced",
            "quotation",
            "bill of quantities",
            "boq",
            "commercial",
            "payment",
            "payments",
            "invoice",
            "currency",
            "tax",
            "vat",
            "bid bond",
            "bid security",
            "performance bond",
            "bank guarantee",
            "financial",
            "audited accounts",
            "turnover",
            "cost",
            "costs",
            "schedule of rates",
            "discount",
            "insurance",
            "prix",
            "bordereau des prix",
            "devis",
            "montant",
            "financier",
            "financière",
            "paiement",
            "paiements",
            "facture",
            "monnaie",
            "devise",
            "tva",
            "impôts",
            "taxes",
            "fiscale",
            "garantie de soumission",
            "garantie d offre",
            "garantie de bonne exécution",
            "garantie bancaire",
            "caution",
            "comptes audités",
            "bilan",
            "bilans",
            "chiffre d affaires",
            "rabais",
            "assurance",
            "assurances",
        ],
    ),
    (
        Department::CoreTechnical,
        &[
            "method statement",
            "methodology",
            "execution plan",
            "project execution",
            "engineering",
            "specification",
            "specifications",
            "design",
            "drawings",
            "technical",
            "equipment",
            "construction",
            "installation",
            "commissioning",
            "work breakdown",
            "scope of work",
            "fabrication",
            "materials",
            "méthodologie",
            "méthodes d exécution",
            "plan d exécution",
            "ingénierie",
            "spécifications",
            "spécification",
            "conception",
            "plans de conception",
            "technique",
            "matériel",
            "équipement",
            "équipements",
            "travaux",
            "mise en service",
            "programme des travaux",
            "calendrier d exécution",
            "matériaux",
        ],
    ),
    (
        Department::LegalHrNationalContent,
        &[
            "legal",
            "law",
            "laws",
            "contract",
            "jurisdiction",
            "national content",
            "local content",
            "nigerian content",
            "ncdmb",
            "hr",
            "human resources",
            "personnel",
            "cv",
            "cvs",
            "curriculum vitae",
            "employment",
            "labour",
            "registration",
            "incorporation",
            "power of attorney",
            "litigation",
            "conflict of interest",
            "anti bribery",
            "anti corruption",
            "indemnity",
            "expatriate",
            "pension",
            "juridique",
            "droit",
            "marché",
            "contrat",
            "contenu local",
            "préférence nationale",
            "ressources humaines",
            "main d œuvre",
            "registre de commerce",
            "immatriculation",
            "procuration",
            "pouvoir",
            "habilitation",
            "contentieux",
            "litige",
            "conflit d intérêts",
            "corruption",
            "groupement",
            "enveloppes",
            "cachetées",
            "paraphé",
            "paraphées",
            "confidentiel",
            "cotisations sociales",
            "cnps",
            "retraite",
        ],
    ),
];

/// A second department shares a requirement when it scores at least this much (UC-01).
pub const SHARE_MIN_SCORE: usize = 2;

/// Keyword scores per department for one text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Routes {
    scores: BTreeMap<Department, usize>,
}

/// The best-scoring department.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    Unique(Department),
    /// Several departments share the top score. This is the first of them in table order.
    Tied(Department),
    Nothing,
}

pub fn route(text: &str) -> Routes {
    let w = words(text);
    let scores = ROUTING
        .iter()
        .map(|(department, phrases)| {
            let score = phrases.iter().filter(|p| has_phrase(&w, p)).map(|p| p.split(' ').count()).sum();
            (*department, score)
        })
        .filter(|(_, score)| *score > 0)
        .collect();
    Routes { scores }
}

impl Routes {
    pub fn score(&self, department: Department) -> usize {
        self.scores.get(&department).copied().unwrap_or(0)
    }

    pub fn top(&self) -> Top {
        let Some(best) = self.scores.values().copied().max() else {
            return Top::Nothing;
        };
        let mut leaders = self.scores.iter().filter(|(_, score)| **score == best).map(|(d, _)| *d);
        match (leaders.next(), leaders.next()) {
            (Some(only), None) => Top::Unique(only),
            (Some(first), Some(_)) => Top::Tied(first),
            (None, _) => Top::Nothing,
        }
    }

    /// Other departments strong enough to share the requirement.
    pub fn sharing(&self, owner: Department) -> BTreeSet<Department> {
        self.scores.iter().filter(|(d, score)| **d != owner && **score >= SHARE_MIN_SCORE).map(|(d, _)| *d).collect()
    }
}
