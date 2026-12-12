//! Short descriptions of what each AI-DLC stage does, for the stage detail panel.

pub fn describe(slug: &str) -> &'static str {
    match slug {
        // Initialization (V2)
        "workspace-scaffold" => "Creates the aidlc/ workspace folders and harness files the workflow needs.",
        "workspace-detection" => "Scans the workspace: greenfield or brownfield, languages, frameworks, build system, and any earlier AI-DLC state to resume.",
        "state-init" => "Creates aidlc-state.md and records scope, depth and the stages to execute.",
        // Ideation (V2)
        "intent-capture" => "Captures the intent: the problem, who it is for, and the outcome wanted.",
        "market-research" => "Researches the market and existing alternatives for the intent.",
        "feasibility" => "Checks technical and business feasibility and the main risks.",
        "scope-definition" => "Fixes what is in and out of scope for this intent.",
        "team-formation" => "Decides which roles and agents take part.",
        "rough-mockups" => "Sketches rough mockups of the main screens or flows.",
        "approval-handoff" => "Presents the ideation results for approval before Inception.",
        // Inception
        "reverse-engineering" => "Brownfield only: documents the existing system (architecture, components, APIs, dependencies, code structure).",
        "practices-discovery" => "Discovers the team's engineering practices and conventions to follow.",
        "requirements-analysis" => "Gathers functional and non-functional requirements, asking clarifying questions in a questions file.",
        "user-stories" => "Writes user stories and personas with acceptance criteria.",
        "workflow-planning" => "Plans which stages to execute or skip and at what depth.",
        "refined-mockups" => "Refines mockups against the requirements and stories.",
        "application-design" => "Designs components, their methods and services, and how they interact.",
        "domain-design" => "Models the domain: entities, aggregates, events and boundaries.",
        "units-generation" => "Splits the work into units of work and records their dependencies.",
        "contract-design" => "Defines the contracts (APIs, events, schemas) between units.",
        "delivery-planning" => "Plans delivery: bolt order, the walking skeleton, and milestones.",
        // Construction (per unit)
        "functional-design" => "Per unit: business logic, domain model and business rules.",
        "nfr-requirements" => "Per unit: non-functional requirements (performance, security, scale) and tech stack choices.",
        "nfr-design" => "Per unit: design patterns and components that meet the NFRs.",
        "infrastructure-design" => "Per unit: maps the design to infrastructure services and deployment.",
        "code-generation" => "Per unit: writes a code generation plan for approval, then generates code and tests.",
        "build-and-test" => "Builds all units and runs unit, integration and other tests; writes the test instructions.",
        "ci-pipeline" => "Sets up the CI pipeline for the generated code.",
        // Operation
        "operations" => "Placeholder for deployment and monitoring work (V1).",
        "deployment-pipeline" => "Builds the deployment pipeline.",
        "environment-provisioning" => "Provisions the target environments.",
        "deployment-execution" => "Runs the deployment.",
        "observability-setup" => "Sets up logs, metrics, traces and alarms.",
        "incident-response" => "Prepares runbooks and incident response.",
        "performance-validation" => "Validates performance in the deployed environment.",
        "feedback-optimization" => "Collects feedback and plans improvements.",
        _ => "No description for this stage.",
    }
}
