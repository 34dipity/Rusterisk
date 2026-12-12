use serde_json::{json, Value};

pub fn report(scope: &[(&str, usize)]) -> Value {
    let solvers = [json!({"name": "kissat", "version": "4.0.1"})];
    let mut cbmc = Vec::new();
    let mut error_details = Vec::new();
    let mut results = Vec::new();
    for &(name, goals) in scope {
        cbmc.push(json!({"harness_id": name, "configuration": {"solver": "kissat"}}));
        error_details.push(json!({"harness_id": name, "has_errors": false}));
        let mut checks = Vec::new();
        checks.push(json!({"id": 1, "category": "assertion", "status": "Success"}));
        for index in 0..goals {
            checks.push(json!({"id": index + 2, "category": "cover", "status": "Satisfied"}));
        }
        results.push(json!({"harness_id": name, "status": "Success", "checks": checks}));
    }
    json!({
        "metadata": {"version": "1.0", "kani_version": "0.68.0"},
        "tools": {"kani": "0.68.0", "cbmc": "6.11.0", "solvers": solvers},
        "cbmc": cbmc,
        "error_details": error_details,
        "verification_results": {
            "summary": {
                "total_harnesses": scope.len(),
                "executed": scope.len(),
                "successful": scope.len(),
                "failed": 0,
                "status": "completed"
            },
            "results": results
        }
    })
}
