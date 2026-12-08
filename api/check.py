"""Validate the examples of api/openapi.yaml and the JSON samples in a directory.

Run through api/check.sh, which provides the pinned environment. Checks:
- every component schema is a valid JSON Schema 2020-12 schema;
- every request and response example validates against its media-type schema, except request
  examples named `invalid_*`, which must be rejected (they prove the schema is strict);
- every `examples` entry of a component schema validates against that schema;
- every `<Schema>__<case>.json` file in the samples directory validates against
  `#/components/schemas/<Schema>`, contains no float, no NaN and no duplicate key.
"""

import argparse
import json
import pathlib
import sys

import yaml
from jsonschema import Draft202012Validator
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012

BASE = "urn:nova-api"


def load_document(path):
    with open(path, encoding="utf-8") as f:
        return yaml.safe_load(f)


def make_validator(registry, pointer):
    return Draft202012Validator({"$ref": f"{BASE}#{pointer}"}, registry=registry)


def resolve(doc, node):
    """Follow a local `$ref` (`#/...`) to its target; other nodes are returned unchanged."""
    while isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if not ref.startswith("#/"):
            raise ValueError(f"non-local $ref {ref}")
        target = doc
        for part in ref[2:].split("/"):
            target = target[part.replace("~1", "/").replace("~0", "~")]
        node = target
    return node


def schema_pointer(doc, schema, fallback):
    """JSON pointer to validate against: the component a `$ref` names, else the inline location."""
    if isinstance(schema, dict) and set(schema) == {"$ref"}:
        return schema["$ref"][1:]
    return fallback


def escape(segment):
    return segment.replace("~", "~0").replace("/", "~1")


def errors_of(validator, value):
    return sorted(validator.iter_errors(value), key=lambda e: list(e.absolute_path))


def check_media(doc, registry, media, pointer, label, is_request, failures):
    """Validate the examples of one media type object. Returns the number of examples checked."""
    schema = media.get("schema")
    examples = media.get("examples", {})
    if schema is None:
        if examples:
            failures.append(f"{label}: examples without a schema")
        return 0
    validator = make_validator(registry, schema_pointer(doc, schema, pointer + "/schema"))
    count = 0
    for name, example in examples.items():
        value = resolve(doc, example).get("value")
        errs = errors_of(validator, value)
        expect_invalid = is_request and name.startswith("invalid_")
        if expect_invalid and not errs:
            failures.append(f"{label} example '{name}': expected to be rejected, but it validates")
        elif not expect_invalid and errs:
            failures.append(f"{label} example '{name}': {errs[0].message} at {list(errs[0].absolute_path)}")
        count += 1
    return count


def check_document(doc, registry, failures):
    count = 0
    for name, schema in doc["components"]["schemas"].items():
        try:
            Draft202012Validator.check_schema(schema)
        except Exception as e:  # SchemaError carries the detail
            failures.append(f"schema {name}: {e}")
            continue
        validator = make_validator(registry, f"/components/schemas/{escape(name)}")
        for i, value in enumerate(schema.get("examples", [])):
            errs = errors_of(validator, value)
            if errs:
                failures.append(f"schema {name} example {i}: {errs[0].message}")
            count += 1
    for path, item in doc["paths"].items():
        for method, op in item.items():
            if method not in {"get", "put", "post", "delete", "patch"}:
                continue
            base = f"/paths/{escape(path)}/{method}"
            label = f"{method.upper()} {path}"
            if "requestBody" in op:
                body = resolve(doc, op["requestBody"])
                ref = op["requestBody"].get("$ref")
                body_ptr = ref[1:] if ref else base + "/requestBody"
                for mt, media in body.get("content", {}).items():
                    ptr = f"{body_ptr}/content/{escape(mt)}"
                    count += check_media(doc, registry, media, ptr, f"{label} request", True, failures)
            for status, response in op.get("responses", {}).items():
                ref = response.get("$ref")
                resp_ptr = ref[1:] if ref else f"{base}/responses/{status}"
                resolved = resolve(doc, response)
                content = resolved.get("content", {})
                if status.startswith(("2", "4", "5")) and status != "204" and not content:
                    failures.append(f"{label} {status}: no response body schema")
                for mt, media in content.items():
                    if not media.get("examples"):
                        failures.append(f"{label} {status}: no example")
                    ptr = f"{resp_ptr}/content/{escape(mt)}"
                    count += check_media(doc, registry, media, ptr, f"{label} {status}", False, failures)
    return count


def reject_float(token):
    raise ValueError(f"float {token} (the API uses integers only)")


def reject_constant(token):
    raise ValueError(f"{token} is not JSON")


def no_duplicates(pairs):
    seen = {}
    for key, value in pairs:
        if key in seen:
            raise ValueError(f"duplicate key {key!r}")
        seen[key] = value
    return seen


def check_samples(doc, registry, directory, failures):
    schemas = doc["components"]["schemas"]
    files = sorted(directory.glob("*.json")) if directory.is_dir() else []
    for file in files:
        schema_name, sep, case = file.stem.partition("__")
        if not sep or not case:
            failures.append(f"{file.name}: name must be <Schema>__<case>.json")
            continue
        if schema_name not in schemas:
            failures.append(f"{file.name}: unknown schema '{schema_name}'")
            continue
        try:
            value = json.loads(
                file.read_bytes().decode("utf-8"),
                parse_float=reject_float,
                parse_constant=reject_constant,
                object_pairs_hook=no_duplicates,
            )
        except ValueError as e:
            failures.append(f"{file.name}: {e}")
            continue
        validator = make_validator(registry, f"/components/schemas/{escape(schema_name)}")
        errs = errors_of(validator, value)
        if errs:
            failures.append(f"{file.name}: {errs[0].message} at {list(errs[0].absolute_path)}")
    return len(files)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("document", type=pathlib.Path)
    parser.add_argument("samples", type=pathlib.Path)
    parser.add_argument("--require-samples", action="store_true")
    args = parser.parse_args()

    doc = load_document(args.document)
    registry = Registry().with_resource(BASE, Resource(contents=doc, specification=DRAFT202012))
    failures = []
    examples = check_document(doc, registry, failures)
    samples = check_samples(doc, registry, args.samples, failures)

    print(f"examples: {examples} checked")
    if samples:
        print(f"samples: {samples} checked in {args.samples}")
    else:
        print(f"samples: none in {args.samples} (written by the API host tests, task 3.3)")
        if args.require_samples:
            failures.append("--require-samples: no sample found")
    for failure in failures:
        print(f"FAIL {failure}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
