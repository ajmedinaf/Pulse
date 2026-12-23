"""Writes the synthetic ticket workload used in docs/enterprise-test.md (same file every run)."""
import json, random

random.seed(7)
who = ["finance", "HR", "logistics", "sales", "legal", "IT", "procurement", "facilities"]
issue = ["cannot log in to the portal", "was charged twice on invoice", "needs access to the shared drive",
         "reports a delayed shipment", "asks to change bank details", "found an error in the payslip",
         "has a VPN that drops every hour", "requests a new laptop", "disputes a contract renewal date",
         "cannot approve a purchase order"]
detail = ["This started after the last update.", "It blocks the monthly close.",
          "The customer is waiting for an answer today.", "A screenshot was attached to the earlier email.",
          "Two colleagues see the same behaviour.", "The deadline is Friday.",
          "We tried restarting without success.", "Please keep the data confidential."]
with open("tickets.jsonl", "w") as out:
    for n in range(2000):
        body = " ".join(random.choice(detail) for _ in range(34))
        prompt = (f"Ticket {n}: an employee in {random.choice(who)} {random.choice(issue)}. {body} "
                  "Reply with one word, the team that should handle it: Finance, HR, IT, Legal or Operations.")
        out.write(json.dumps({"prompt": prompt}) + "\n")
