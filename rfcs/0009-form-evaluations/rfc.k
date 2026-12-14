import packs.rfc
import ael.ref

rfc.Proposal("form_evaluations") {
    title = "Authoring form evaluations"
    abstract = "Compare human and agent performance on equivalent Redis tasks using verified graph changes and blinded review."
    affects = [ref.component("repo_automation"), ref.component("ael_cli")]
    depends_on = ["0005"]
}
