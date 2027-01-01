//! What tenders call things: the phrases that name one and the same thing, grouped by concept.
//!
//! A bid manager asks for "a down payment" and the clause says "advance payment". Both are the
//! concept `advance payment`. The table holds the general vocabulary of procurement and of
//! engineering, construction and maintenance contracts. An entry belongs here only when a bid
//! professional would expect it in tenders generally. None may exist for the sake of one
//! question: `eval/golden/` measures this table, so a phrase copied from there measures nothing.
//!
//! A phrase is written in plain lowercase words. The matcher reduces it to word roots, so one
//! form of each word is enough ("inspect" also reads "inspection"), and lets words that carry no
//! meaning stand between its words, so "keep open" also reads "keep our offer open".

/// How much a concept says about which clause a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Names one thing a tender asks for, such as a performance bond. A clause that does not hold
    /// it is about something else, however many other words the two share.
    Subject,
    /// Another word for the same idea.
    Topic,
    /// What the question wants to know about the thing: how much, how long, to which standard.
    Detail,
    /// A physical unit that must match across equivalent spellings without inflating subject weight.
    Unit,
}

impl Role {
    pub(crate) const fn weight(self) -> f64 {
        match self {
            Self::Subject => 2.0,
            Self::Topic => 1.0,
            Self::Detail | Self::Unit => 0.5,
        }
    }

    pub(crate) const fn is_detail(self) -> bool {
        matches!(self, Self::Detail | Self::Unit)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Concept {
    pub(crate) role: Role,
    /// The first phrases of the wider concepts this one belongs to. A clause about a bid bond is
    /// a clause about a bond. A question about a bid bond is not one about any bond.
    pub(crate) broader: &'static [&'static str],
    /// The first phrase also names the concept.
    pub(crate) phrases: &'static [&'static str],
    pub(crate) keep_head: bool,
}

const fn subject(phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Subject, broader: &[], phrases, keep_head: false }
}

const fn kind_of(broader: &'static [&'static str], phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Subject, broader, phrases, keep_head: false }
}

const fn person_kind(broader: &'static [&'static str], phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Subject, broader, phrases, keep_head: true }
}

const fn topic(phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Topic, broader: &[], phrases, keep_head: false }
}

const fn detail(phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Detail, broader: &[], phrases, keep_head: false }
}

const fn unit(phrases: &'static [&'static str]) -> Concept {
    Concept { role: Role::Unit, broader: &[], phrases, keep_head: false }
}

/// The concept a pass/fail requirement holds, whatever its words.
pub(crate) const REJECTED: &str = "rejected";
/// The concept an optional requirement holds, whatever its words.
pub(crate) const OPTIONAL: &str = "optional";
/// The concept a clause holds when it states a number, whatever the number counts.
pub(crate) const QUANTITY: &str = "how many";

#[rustfmt::skip]
pub(crate) const CONCEPTS: &[Concept] = &[
    // The bid itself.
    subject(&["site visit", "visit site", "site tour", "site walkover", "job walk", "site inspection visit"]),
    subject(&["pre bid meeting", "pre tender meeting", "prebid meeting", "pre bid conference", "bidders conference", "supplier briefing", "tender briefing", "briefing session", "site meeting", "clarification meeting"]),
    subject(&["bid validity", "tender validity", "offer validity", "validity period", "validity of tender", "validity of bid", "tender valid", "bid valid", "offer valid", "proposal valid", "remain valid", "stay valid", "keep valid", "remain open", "stay open", "keep open", "hold open", "open for acceptance", "validité de l offre", "validité des offres", "demeurer valide", "rester valide"]),
    subject(&["alternative tender", "alternative bid", "alternative proposal", "alternative offer", "variant bid", "variant"]),
    subject(&["form of tender", "form of bid", "form of proposal", "letter of tender", "letter of bid", "bid submission form", "offer letter"]),
    topic(&["clarification", "query", "question", "enquiry", "request for information", "rfi"]),
    topic(&["late tender", "late bid", "late submission", "late proposal", "late offer", "arrive late", "submit late", "arrive after deadline", "received after deadline", "submitted after deadline", "received after closing", "miss deadline"]),
    topic(&[REJECTED, "disqualified", "disqualification", "thrown out", "knocked out", "knockout", "ruled out", "excluded", "eliminated", "non compliant", "non responsive", "pass fail", "not considered", "not evaluated", "rejeté", "rejetée", "éliminé", "éliminée", "irrecevable", "non conforme"]),
    topic(&["portal", "e tendering", "etendering", "e tender", "e procurement", "online", "website", "electronic submission", "electronically", "upload"]),
    topic(&["copy", "hard copy", "paper copy", "printed copy", "duplicate"]),
    topic(&["pdf", "soft copy", "electronic copy", "file format", "digital copy"]),
    topic(&["envelope", "sealed envelope", "sealed package", "sealed pack", "sealed", "enveloppe", "cachetée", "cachetées", "pli fermé"]),
    topic(&["language", "english", "french", "arabic", "portuguese", "spanish", "translate", "translation"]),
    topic(&["page limit", "pages", "maximum pages", "number of pages"]),
    topic(&["technical proposal", "technical offer", "technical bid", "technical envelope"]),
    topic(&["commercial proposal", "commercial offer", "commercial bid", "financial proposal", "financial offer", "price proposal", "commercial envelope"]),
    subject(&["addendum", "addenda", "corrigendum", "tender bulletin", "tender amendment"]),
    topic(&["acknowledge", "acknowledge receipt", "confirm receipt", "confirm received", "confirmation of receipt"]),
    topic(&["return", "send back", "give back", "hand back", "come back", "ship back", "bring back", "take back"]),
    topic(&["sign", "signature", "signatory", "countersign"]),
    topic(&["exception", "deviation", "departure", "change to terms", "change to contract", "contract qualification"]),
    topic(&["terms and conditions", "conditions of contract", "contract terms", "contract conditions", "terms of contract", "general conditions", "special conditions"]),
    subject(&["limitation of liability", "limit of liability", "liability cap", "cap on liability", "liability limit"]),

    // The company.
    topic(&["authority", "authorisation", "authorization", "habilitation"]),
    kind_of(&["authority"], &["power of attorney", "letter of authority", "letter of authorisation", "authority to sign", "authorised to sign", "signing authority", "board resolution", "pouvoir du mandataire", "procuration", "habilitation à signer"]),
    subject(&["certificate of incorporation", "incorporation", "company registration", "business registration", "certificate of registration", "registration certificate", "business licence", "trading licence", "trade licence", "articles of association", "memorandum of association"]),
    subject(&["contractor licence", "contractor registration", "contractor class", "contractor grade", "contractor classification", "building licence", "construction licence"]),
    subject(&["supplier registration", "vendor registration", "supplier database", "vendor list", "prequalification", "registered supplier", "approved supplier list"]),
    subject(&["tax clearance", "tax compliance", "tax certificate", "tax paid", "tax affairs", "tax registration", "tax identification number"]),
    topic(&["tax authority", "revenue authority", "revenue service", "inland revenue"]),
    subject(&["social security contribution", "social security certificate", "pension contribution", "pension clearance"]),
    subject(&["litigation", "arbitration", "court case", "court proceedings", "legal proceedings", "legal action", "legal dispute", "legal claim", "lawsuit", "dispute", "sued"]),
    subject(&["insolvency", "insolvent", "bankruptcy", "bankrupt", "winding up", "receivership", "liquidation"]),
    subject(&["conflict of interest", "conflicting interest", "related party", "relationship with client", "relationship with employer"]),
    subject(&["anti bribery", "bribery", "bribe", "anti corruption", "corruption", "corrupt practice", "fraud", "iso 37001", "integrity pact", "facilitation payment"]),
    subject(&["modern slavery", "slavery", "forced labour", "human trafficking"]),
    subject(&["child labour", "underage", "under 18", "years of age", "minimum age", "age limit"]),
    subject(&["exclusion ground", "ground for exclusion", "debarment", "debarred", "blacklist", "sanctions list"]),
    subject(&["joint venture", "jv", "consortium", "consortia", "joint bid", "jointly and severally", "joint and several", "partnership", "groupement", "coentreprise"]),
    subject(&["subcontract", "subcontractor", "sub contract", "sub contractor", "sublet", "sub let", "outsource"]),
    subject(&["confidentiality", "non disclosure", "nda", "confidentiel", "confidentielle", "confidentialité"]),
    subject(&["data protection", "personal data", "data privacy", "gdpr"]),
    subject(&["intellectual property", "copyright", "patent"]),
    subject(&["local office", "local agent", "local branch", "local representative", "branch office", "registered office", "office in country", "in country office"]),
    subject(&["local content", "national content", "in country value", "icv", "local participation", "local labour", "local worker", "local workforce", "local citizen", "local people", "local staff", "local community", "local employment", "local hire", "citizen", "national workforce", "indigenous", "host community", "host county", "host region", "contenu local"]),

    // Bonds and guarantees.
    topic(&["security", "bond", "guarantee", "surety", "surety bond", "bank guarantee", "standby letter of credit"]),
    kind_of(&["security"], &["bid security", "bid bond", "bid guarantee", "tender security", "tender bond", "tender guarantee", "bid deposit", "tender deposit", "earnest money", "emd", "garantie d offre", "garantie de soumission", "caution de soumission"]),
    kind_of(&["security"], &["performance bond", "performance security", "performance guarantee", "performance bank guarantee"]),
    kind_of(&["security"], &["advance payment guarantee", "advance payment bond", "advance payment security"]),
    kind_of(&["security"], &["retention bond", "retention guarantee", "retention money guarantee"]),
    kind_of(&["security"], &["warranty bond", "maintenance bond", "defects bond"]),
    kind_of(&["security"], &["parent company guarantee", "parent guarantee", "group guarantee", "corporate guarantee", "pcg", "parent company"]),

    // Insurance.
    topic(&["insurance", "insured", "insurance policy", "insurance cover"]),
    kind_of(&["insurance"], &["public liability", "third party liability", "third party insurance", "general liability"]),
    kind_of(&["insurance"], &["employer liability", "workmen compensation", "workman compensation", "worker compensation"]),
    kind_of(&["insurance"], &["professional indemnity", "professional liability", "design liability", "design indemnity"]),
    kind_of(&["insurance"], &["contractor all risks", "construction all risks", "all risks insurance", "erection all risks", "works insurance"]),
    kind_of(&["insurance"], &["motor insurance", "vehicle insurance", "motor vehicle liability"]),
    kind_of(&["insurance"], &["marine insurance", "cargo insurance", "transit insurance", "goods in transit"]),

    // Money.
    subject(&["audited accounts", "audited financial statement", "audited statement", "financial statement", "financial accounts", "annual accounts", "company accounts", "management accounts", "balance sheet", "profit and loss"]),
    subject(&["turnover", "revenue", "annual sales", "annual income", "yearly income"]),
    subject(&["liquid assets", "liquidity", "line of credit", "credit line", "credit facility", "working capital", "cash flow", "cash resources", "access to credit"]),
    subject(&["bank reference", "reference from bank", "letter from bank"]),
    topic(&["fixed price", "fixed", "firm", "firm price", "hold firm", "price adjustment", "price escalation", "price variation", "price increase", "price fluctuation", "price revision", "escalation", "inflation"]),
    topic(&["currency", "dollar", "usd", "euro", "eur", "pound", "gbp", "naira", "ngn", "shilling", "kes", "ugx", "tzs", "rand", "zar", "cedi", "dirham", "aed", "riyal", "sar", "qar", "cfa franc"]),
    topic(&["tax", "vat", "value added tax", "sales tax", "customs duty", "import duty", "withholding tax", "levy"]),
    subject(&["price schedule", "schedule of prices", "schedule of rates", "pricing schedule", "bill of quantities", "boq", "price breakdown"]),
    topic(&["lump sum", "single price"]),
    topic(&["price", "cost"]),
    subject(&["advance payment", "payment in advance", "paid in advance", "down payment", "upfront payment", "payment upfront", "up front payment", "payment up front", "paid up front", "money up front", "prepayment", "pre payment", "mobilisation advance", "mobilisation payment"]),
    topic(&["payment terms", "terms of payment", "payment period", "interim payment", "progress payment", "stage payment", "milestone payment", "invoice"]),
    subject(&["retention", "retention money", "retain", "withhold", "hold back", "keep back"]),
    subject(&["liquidated damages", "delay damages", "damages for delay", "penalty", "delay penalty", "late completion", "ld", "lds"]),
    subject(&["defects liability", "defect liability", "defects liability period", "defects notification period", "defects correction period", "warranty", "warranty period", "guarantee period", "maintenance period"]),
    subject(&["value engineering", "cost saving proposal", "cost saving idea", "cost reduction proposal"]),

    // Track record and people.
    topic(&["experience", "track record", "past performance", "previous project", "previous work", "previous contract", "previous job", "past project", "similar project", "similar work", "similar contract", "similar job", "reference project", "have completed", "have successfully completed", "have finished", "have executed", "have undertaken", "have carried out", "have managed", "have delivered", "have performed", "have constructed", "have built", "have worked"]),
    subject(&["client reference", "customer reference", "reference letter", "letter of reference", "letter of recommendation", "reference from client", "testimonial", "referee"]),
    topic(&["key personnel", "key staff", "key people", "project team", "proposed team", "nominee"]),
    subject(&["cv", "curriculum vitae", "resume", "résumé"]),
    topic(&["qualification", "degree", "diploma", "chartered", "professional registration"]),
    person_kind(&["people"], &["project manager", "project director"]),
    person_kind(&["people"], &["site manager", "construction manager", "site agent", "site superintendent"]),
    person_kind(&["people"], &["site engineer", "resident engineer"]),
    person_kind(&["people"], &["contract manager", "contracts manager", "account manager"]),
    person_kind(&["people", "hse"], &["hse manager", "hse officer", "hse adviser", "hse advisor", "hse supervisor", "safety manager", "safety officer", "safety adviser", "safety advisor", "safety supervisor", "health and safety manager", "health and safety officer"]),
    person_kind(&["people"], &["quality manager", "qa manager", "qc manager", "qa qc manager", "quality assurance manager", "quality control manager"]),
    person_kind(&["people"], &["planning engineer", "planner"]),
    person_kind(&["people"], &["design manager", "lead designer", "design lead"]),
    topic(&["train", "teach", "instruct", "training course", "induction", "familiarisation", "knowledge transfer"]),
    detail(&["people", "person", "personnel", "staff", "employee", "worker", "workforce", "labour", "crew", "manpower", "team", "operator", "opérateur"]),
    detail(&["full time", "dedicated", "temps plein", "dédié"]),
    subject(&["organisation chart", "organization chart", "organisational chart", "org chart", "organogram", "organisation structure", "reporting structure"]),
    person_kind(&["people"], &["apprentice", "apprenticeship", "trainee", "intern"]),
    topic(&["employ", "hire", "recruit", "take on"]),
    subject(&["expatriate", "visa", "immigration", "foreign worker"]),

    // Health and safety.
    topic(&["hse", "hsse", "ehs", "qhse", "ohs", "safety", "health and safety", "health safety environment", "health safety and environment", "occupational health", "occupational health and safety", "workplace safety"]),
    kind_of(&["hse"], &["hse plan", "safety plan", "health and safety plan", "hse management plan", "safety management plan", "construction phase plan"]),
    kind_of(&["hse"], &["iso 45001", "ohsas 18001", "safety management system", "health and safety management system", "hse management system", "safety system", "health and safety system"]),
    kind_of(&["hse"], &["hse policy", "safety policy", "health and safety policy"]),
    kind_of(&["hse", "injury"], &["injury rate", "injury frequency", "lost time injury", "recordable injury", "total recordable", "ltif", "ltifr", "ltir", "trir", "trif", "trifr", "accident rate", "accident frequency", "accident statistics", "accident record", "safety statistics", "safety record"]),
    topic(&["incident", "accident", "near miss", "dangerous occurrence"]),
    topic(&["injury", "injured", "casualty", "hurt"]),
    topic(&["evacuation", "evacuate", "medical evacuation", "medevac"]),
    subject(&["emergency response", "emergency response plan", "emergency plan", "emergency procedure", "emergency preparedness", "contingency plan", "evacuation plan"]),
    kind_of(&["hse"], &["ppe", "personal protective equipment", "protective equipment", "protective clothing", "safety equipment", "safety gear", "hard hat", "safety helmet", "safety boots"]),
    subject(&["permit to work", "ptw", "work permit", "hot work permit"]),
    subject(&["risk assessment", "risk analysis", "hazard analysis", "hazard identification", "job safety analysis", "jsa", "jha", "hazid"]),
    subject(&["hazop", "hazard and operability"]),
    subject(&["method statement", "work method", "methodology"]),
    subject(&["coshh", "hazardous substance", "hazardous material", "hazardous chemical", "safety data sheet", "msds", "sds"]),
    subject(&["rope access", "irata", "abseil"]),
    subject(&["offshore survival", "sea survival", "survival training", "survival certificate", "survival course", "bosiet", "foet", "huet"]),
    subject(&["medical certificate", "medical examination", "medical fitness", "fitness certificate", "fit to work", "offshore medical"]),
    subject(&["h2s", "hydrogen sulphide", "hydrogen sulfide", "sour gas"]),
    subject(&["first aid", "first aider", "paramedic", "site clinic"]),
    subject(&["drug and alcohol", "alcohol testing", "drug testing"]),
    subject(&["security guard", "site security", "security personnel", "security service", "security plan"]),
    subject(&["traffic management plan", "traffic plan", "traffic management", "traffic control plan", "road safety plan"]),
    subject(&["lifting plan", "lifting operation"]),
    topic(&["noise", "noisy", "quiet", "decibel", "sound level"]),
    topic(&["dangerous", "hazardous", "high risk"]),

    // Environment.
    subject(&["environmental management", "environmental management system", "environmental certificate", "iso 14001"]),
    subject(&["environmental management plan", "environmental plan", "environmental and social management plan", "esmp", "cemp", "cesmp"]),
    subject(&["environmental impact assessment", "environmental and social impact assessment", "environmental impact", "eia", "esia"]),
    subject(&["energy management", "iso 50001"]),
    topic(&["waste", "rubbish", "garbage", "debris", "scrap"]),
    topic(&["dispose", "disposal", "discharge", "discard", "dump", "get rid"]),
    topic(&["spill", "spillage", "leak", "pollution"]),
    topic(&["carbon", "greenhouse gas", "emissions", "net zero", "sustainability"]),

    // Quality, inspection and other management systems.
    subject(&["quality management", "quality management system", "quality system", "quality certificate", "qms", "iso 9001"]),
    subject(&["quality plan", "project quality plan", "quality assurance plan", "quality control plan", "quality management plan", "qa plan", "qa qc plan", "pqp"]),
    subject(&["inspection and test plan", "inspection test plan", "inspection plan", "itp"]),
    subject(&["information security", "cyber security", "cybersecurity", "data security", "isms", "iso 27001"]),
    subject(&["business continuity", "disaster recovery", "iso 22301"]),
    topic(&["accredit", "ukas", "iso iec 17025", "iso 17025"]),
    topic(&["non destructive testing", "ndt", "nde", "radiography", "radiographic testing", "ultrasonic testing", "x ray", "magnetic particle", "dye penetrant"]),
    subject(&["welding procedure", "weld procedure", "wps", "pqr", "procedure qualification record"]),
    subject(&["welder certificate", "welder certification", "welder qualification", "qualified welder", "certified welder", "coded welder", "welder coded"]),
    subject(&["factory acceptance test", "factory acceptance", "factory test", "factory inspection", "witness test"]),
    subject(&["test report", "test certificate", "type test", "type test report", "type test certificate"]),
    subject(&["material certificate", "mill certificate", "material test certificate", "material traceability"]),
    subject(&["manufacturer authorisation", "authorised dealer", "authorised distributor"]),
    topic(&["manufacturer", "maker", "producer", "oem"]),
    kind_of(&["manufacturer"], &["approved manufacturer", "approved manufacturers list", "approved vendor", "approved vendor list", "named manufacturer", "aml", "avl", "fabricant agréé", "fournisseur agréé"]),
    topic(&["inspect", "check", "examine"]),

    // Engineering, construction and handover.
    subject(&["shop drawing", "fabrication drawing", "workshop drawing"]),
    subject(&["as built", "as built drawing", "as constructed", "record drawing"]),
    subject(&["operation and maintenance manual", "o m manual", "operating manual", "maintenance manual", "user manual", "operating instruction"]),
    topic(&["completion", "finish", "completion date", "time for completion", "work completed", "complete work", "project completed", "complete project"]),
    topic(&["handover", "taking over", "practical completion", "substantial completion", "mechanical completion", "completion certificate"]),
    topic(&["commence", "start", "begin", "commencement date", "start date", "effective date"]),
    subject(&["project schedule", "project programme", "work programme", "programme of works", "construction programme", "construction schedule", "work schedule", "gantt chart", "gantt", "bar chart", "primavera"]),
    subject(&["execution plan", "construction execution plan", "project execution plan", "construction plan"]),
    subject(&["progress report", "report progress", "status report", "monthly report", "weekly report"]),
    subject(&["bim", "building information modelling", "building information model"]),
    subject(&["geotechnical investigation", "geotechnical report", "geotechnical survey", "soil investigation", "soil test", "soil report", "soil survey", "ground investigation", "ground conditions", "site investigation", "borehole"]),
    subject(&["topographic survey", "topographical survey", "land survey"]),
    subject(&["feasibility study", "feasibility assessment", "feasibility report", "feasibility"]),
    subject(&["spare part", "spare", "replacement part"]),
    topic(&["generator", "standby generator", "standby power", "emergency power", "backup power", "back up power", "ups"]),
    topic(&["outage", "shutdown", "shut down", "switch off", "power failure", "power cut", "mains failure", "blackout", "isolation"]),
    subject(&["wheelchair", "disabled", "disability", "disabled access", "wheelchair access"]),
    topic(&["horizontal directional drilling", "hdd", "directional drilling", "trenchless"]),
    topic(&["pressure safety valve", "safety valve", "relief valve", "pressure relief valve", "psv", "prv"]),
    topic(&["pipe", "piping", "pipework", "line pipe"]),
    topic(&["coat", "paint"]),
    topic(&["route", "right of way", "alignment", "corridor", "wayleave"]),
    topic(&["road", "highway"]),
    topic(&["mobilise", "deploy"]),
    topic(&["drone", "uav", "unmanned aerial"]),
    subject(&["accommodation", "living quarters"]),

    // Everyday words for the same idea.
    topic(&["notice", "advance notice", "prior notice", "in advance", "beforehand", "notice period", "préavis"]),
    topic(&["existing", "existant", "existante"]),
    subject(&["service life", "design life", "working life", "useful life", "operating life", "lifespan", "expected life", "designed to last", "durée de vie"]),
    topic(&["equipment", "plant", "machinery", "apparatus", "kit", "équipement", "matériel"]),
    subject(&["mechanical and electrical", "electromechanical", "electrical plant", "electrical equipment", "mechanical plant", "électromécanique"]),
    topic(&["procure", "purchase", "buy", "acquérir"]),
    topic(&["record", "log", "enter"]),
    topic(&["sample", "example", "specimen"]),
    topic(&["idea", "suggestion"]),
    topic(&["photograph", "photo", "picture"]),
    topic(&["interface", "bridging", "link", "connect"]),
    detail(&["previous", "past", "earlier", "prior", "former"]),
    detail(&["large", "big"]),
    detail(&["section", "part", "stretch", "portion"]),
    detail(&["project", "job", "contract"]),
    detail(&["document", "documentation", "paperwork", "papers", "proof", "evidence"]),
    detail(&[OPTIONAL, "voluntary", "desirable", "leave out", "facultatif", "optionnel"]),
    detail(&["annual", "yearly", "per year", "each year", "every year", "per annum"]),
    detail(&["how often", "daily", "weekly", "fortnightly", "monthly", "quarterly"]),
    detail(&["minimum", "at least", "not less than", "no less than"]),
    detail(&["maximum", "limit", "not exceed", "no more than", "not more than", "up to", "at most"]),
    detail(&["exceed", "above", "more than", "greater than", "in excess"]),
    detail(&[QUANTITY, "how much", "how big", "how large", "what size", "what amount", "what percentage", "what share", "what proportion", "percent", "per cent", "amount", "size", "number", "value", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "twelve", "fifteen", "twenty", "thirty", "forty", "fifty", "hundred", "million"]),
    detail(&["how long", "how soon", "how quickly", "how fast", "how early", "by when", "when", "what date", "hour", "day", "week", "month", "year", "date", "calendar"]),
    detail(&["deadline", "closing date", "closing time", "due date", "submission date", "submission deadline", "cut off", "cutoff"]),
    unit(&["kilowatt hour", "kwh"]),
    unit(&["megawatt", "mw"]),
    unit(&["kilovolt", "kv"]),
    unit(&["kilometre", "kilometer", "km"]),
    unit(&["megapascal", "mpa"]),
    detail(&["standard", "code of practice", "specification", "in accordance with", "comply with", "iso", "iec", "api", "asme", "astm", "bs", "en", "ansi", "ieee", "nfpa"]),
];

/// Words that carry no meaning for matching a question to a clause. The confidence rule leaves out
/// only these.
pub(crate) const STOPWORDS: &str = "\
    a an the and or of to in on for with by at from as is are be been was were this that these those it its we our \
    us you your they their do does did have has had any all each shall must should will would can could may need \
    needs required require requires requirement tender tenders tenderer tenderers bid bids bidder bidders \
    contractor contractors proposal proposals submission submissions rfp itt rfq itb requirements mandatory \
    currently current whether still already what which who how when where why there if not no yes about than also \
    such per valid address addressed \
    le la les de du des d l un une et ou en pour par sur sous dans avec sans ne pas que qui est sont sera seront \
    soit se au aux ce cette ces son sa ses tout toute tous toutes quel quelle quels quelles comment où quand \
    soumissionnaire soumissionnaires offre offres doit doivent devra devront faut il y";

/// Words that frame a question or a clause and say nothing of its subject: the parties, and the
/// everyday verbs of asking, giving and sending. Finding a clause leaves these out too. The
/// confidence rule does not, so a question that says "submit" is matched at high confidence only
/// to a clause that says it.
pub(crate) const FRAMING: &str = "\
    s i me my he she his her him them theirs ours one ones some every both either else so then but while because \
    just only even much many more most less least very too up down out off over into onto before after during within \
    without between through under until since being am might cannot anything something nothing everything anyone \
    someone everyone thing things way here again other another same own whose whom whoever however offer \
    offers client employer company buyer customer owner purchaser supplier suppliers compulsory obligatory \
    necessary essential needed asked ask asks asking want wants wanted expect expects expected allow allowed \
    allows permitted able possible submit submits submitted provide provides provided providing give gives given \
    giving send sends sent sending supply supplies supplied furnish furnished include includes included including \
    attach attached enclose enclosed present get gets getting got make makes made making put keep keeps kept \
    keeping hold holds held holding take takes taken taking go goes going come comes use uses used using show \
    shows shown showing tell tells say says let lets see look looking mean means happen happens apply applies \
    applicable follow follows set relevant appropriate responsible qualify qualifies please thanks ensure carry \
    carries cover covers covering covered stay stays remain remains become becomes \
    forward meet meets \
    fournir soumettre remettre joindre présenter produire indiquer préciser inclure annexer obligatoire requis \
    requise nécessaire maître ouvrage acheteur entrepreneur prestataire fournisseur titulaire proposer \
    utiliser appliquer respecter satisfaire demeurer rester";

/// The most common English verbs, adjectives and adverbs. They seldom name what a tender asks for,
/// so they weigh as little as a [`Role::Detail`]. Words that also name a tender document, such as
/// "plan", "report" and "claim", are not here, and neither is any other noun.
pub(crate) const EVERYDAY: &str = "\
    add agree answer appear argue arrive avoid become begin believe break bring build buy call care catch cause \
    change choose clear close consider contain continue create cut deal decide describe develop discuss do draw \
    drive drop end enter exist explain fall feel fight fill find finish fit fly forget grow hear help hit hope \
    identify imagine improve increase involve join know lay lead learn leave like listen live lose manage matter \
    mention mind miss move obtain occur open outline pass pick play prefer prepare prevent produce prove pull \
    push raise reach read realise receive recognise reduce refer remember remove replace reply rest rise run save \
    seem sell serve settle sit speak spend stand start stick stop suffer suggest suppose talk teach tend \
    think throw touch travel try turn understand wait walk watch win wish wonder work worry write \
    begun broken bought brought chosen found felt heard known led left lost met seen sold spent spoken stood taught \
    thought thrown understood won worn \
    new old good bad best better great little small long short high low early late first last next different whole \
    full real sure easy hard ready quick quickly fast slow slowly important few right wrong main special usual \
    enough together away back around always never often ever now today soon later yet almost really \
    actually instead";

/// Words after which the rest of a question qualifies the thing it asks about.
pub(crate) const QUALIFIERS: &str = "\
    for in at on under from with without by before after during where when while if because so that which who \
    until through into near between against";
