# MVP QA Checklist

Use this checklist after the four 100% MVP manuals are implemented.

## Verification Commands
- [ ] `npm run build`
- [ ] `cargo test`
- [ ] `graphify update .`

## Test Data
Create or import a CSV with headers:
```csv
Company,Website,Notes
Acme Robotics,https://acme.example,"Industrial robotics vendor focused on warehouse automation."
Northstar Foods,https://northstar.example,"Regional food distributor expanding into institutional buyers."
BrightLedger,https://brightledger.example,"Accounting software for small professional services firms."
```

Add pasted context:
```text
Ideal customer profile: prioritize B2B companies with clear operational pain, recurring workflows, and buying committees. Strong fit signals include automation, compliance, repeatable reporting, and measurable cost savings.
```

## Core Flow
- [ ] Import the CSV and confirm row/column counts.
- [ ] Add the pasted context and confirm it indexes or falls back to keyword retrieval.
- [ ] Enter prompt: `Using @Notes and project context, create an ICP Fit column with High, Medium, or Low and a short reason.`
- [ ] Confirm the plan proposes `ICP Fit` as a new column and lists `Notes` as a source.
- [ ] Confirm estimated calls and warnings are shown before execution.
- [ ] Run the plan and observe progress in the run status strip.
- [ ] Confirm generated cells appear in `ICP Fit`.
- [ ] Export CSV and JSON.

Expected results:
- Import row count equals data rows from CSV.
- Context status shows `indexed` or `fallback_ready` with non-zero chunk count.
- Prompt preview shows retrieval mode and at least one snippet when context is enabled.
- Run status strip shows run id, status, and completed/total cells.
- Export files include the new `ICP Fit` column.

## Guardrails
- [ ] Prompt with no clear target blocks before generation.
- [ ] Prompt with two unresolved target columns blocks before generation.
- [ ] Unknown mention such as `@GhostColumn` blocks before generation.
- [ ] A dependency cycle blocks generation and explains the issue.
- [ ] Canceling a run stops scheduling new cells and records canceled state.

## UX Truth
- [ ] No pause/resume controls are visible unless durable checkpoint resume is implemented.
- [ ] Context preview shows retrieved snippets or clearly labels fallback search.
- [ ] Cost/budget warning appears for large row ranges.
- [ ] Error messages include a next action.

## Blockers / Notes
- [ ] No blockers found.
- Notes:
  - Date/time:
  - Build/test command outputs:
  - Manual validation observations:

