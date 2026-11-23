//! A reduced copy of the controller code the audit navigated: a file without
//! semicolons whose arrows take destructured parameters, have expression
//! bodies and call each other inside template literals.

use crate::language_fixture::Fixture;
use blazingly_json::Value;
use weavatrix_rust::{Weavatrix, tools};

pub(crate) const UTILS: &str = "services/aggregations/utils.js";
pub(crate) const TELEMETRY: &str = "services/attack/telemetry.js";
pub(crate) const SERVICE: &str = "services/attack/service.js";

pub(crate) const UTILS_SOURCE: &str = "\
import {TIME_PERIODS} from './consts.js'

const getGroupByTimeOptions = ({
    minimalGroupBy1m = false,
    groupByForTimeFilter5m = '20s',
} = {}) => ({minimalGroupBy1m, groupByForTimeFilter5m})

const coarseString = (minutes) => (minutes >= TIME_PERIODS.hours48 ? '4h' : null)

const getGroupByTimeString = (minutes, {minimalGroupBy1m, groupByForTimeFilter5m}) => {
    const coarse = coarseString(minutes)
    if (coarse) {
        return coarse
    }
    return minimalGroupBy1m ? '1m' : groupByForTimeFilter5m
}

export const getGroupByTime = (minutes, groupByTimeOptions) =>
    `time(${getGroupByTimeString(minutes, getGroupByTimeOptions(groupByTimeOptions))}) fill(0)`
export const getGroupByTypes = (minutes, groupByTypes = []) => {
    const groupByTime = getGroupByTime(minutes)
    return `${groupByTypes.join(', ')}, ${groupByTime}`
}

export const getGroupByType = (minutes, groupByType, groupByTimeOptions = {}) => {
    const groupByTime = getGroupByTime(minutes, groupByTimeOptions)
    return `${groupByType}, ${groupByTime}`
}
";

pub(crate) const TELEMETRY_SOURCE: &str = "\
const badRequest = (error) => ({status: 400, error})

const parseWholeNumber = (name, value, {defaultValue, min}) => {
    if (value === undefined) {
        return defaultValue
    }
    if (Number(value) < min) {
        throw badRequest(`${name} must be ${min} or more`)
    }
    return Number(value)
}

export const getCapturedFlowsPagination = ({page, resultsPerPage} = {}) => ({
    page: parseWholeNumber('page', page, {defaultValue: 0, min: 0}),
    resultsPerPage: parseWholeNumber('resultsPerPage', resultsPerPage, {defaultValue: 50, min: 1}),
})

export const formatCapturedFlow = ({_id, ...flow}) => ({id: String(_id), ...flow})
";

pub(crate) const SERVICE_SOURCE: &str = "\
import {formatCapturedFlow, getCapturedFlowsPagination} from './telemetry.js'
import {AttackTableDataHandler} from './handler.js'

export async function listFlows(query, flows) {
    const pagination = getCapturedFlowsPagination(query)
    const alertsDataHandler = new AttackTableDataHandler(pagination)
    return flows.map(formatCapturedFlow).concat(alertsDataHandler.rows())
}
";

const HANDLER_SOURCE: &str = "\
export class AttackTableDataHandler {
    constructor(pagination) {
        this.pagination = pagination
    }
    rows() {
        return []
    }
}
";

pub(crate) fn controller() -> (Fixture, Weavatrix) {
    let fixture = Fixture::new();
    fixture.write(
        "services/aggregations/consts.js",
        "export const TIME_PERIODS = {hours48: 2880}\n",
    );
    fixture.write(UTILS, UTILS_SOURCE);
    fixture.write(TELEMETRY, TELEMETRY_SOURCE);
    fixture.write(SERVICE, SERVICE_SOURCE);
    fixture.write("services/attack/handler.js", HANDLER_SOURCE);
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}

pub(crate) fn call(engine: &mut Weavatrix, name: &str, args: Value) -> Value {
    tools::call(engine, name, args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// One-based line and column of the first `needle` on the line holding
/// `context`.
pub(crate) fn locate(source: &str, context: &str, needle: &str) -> (u32, u32) {
    for (index, line) in source.lines().enumerate() {
        if line.contains(context)
            && let Some(column) = line.find(needle)
        {
            return (
                u32::try_from(index).unwrap() + 1,
                u32::try_from(column).unwrap() + 1,
            );
        }
    }
    panic!("{needle} near {context} not found");
}
