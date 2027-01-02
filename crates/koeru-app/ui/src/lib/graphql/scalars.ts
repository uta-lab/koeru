/*
 * SDL の scalar の、画面側の型。
 *
 * 識別子は種類ごとに別の型にする。 テイクの識別子を行の欄へ渡すと型で落ちる
 * （`DEC-XDD1RZ`）。 名前は SDL の scalar と同じにする——`codegen.ts` がこの名前で引く。
 *
 * どれも中身を解釈しない。 作るのは Rust で、画面が作ってよいのは `OperationId` だけ
 * （`~/lib/graphql/client` の `newOperationId`）。
 */
declare const brand: unique symbol;
type Brand<T, B extends string> = T & { readonly [brand]: B };

export type ProjectId = Brand<string, "ProjectId">;
export type ProjectLease = Brand<string, "ProjectLease">;
export type Revision = Brand<string, "Revision">;
export type OperationId = Brand<string, "OperationId">;
export type EventCursor = Brand<string, "EventCursor">;
export type RowId = Brand<string, "RowId">;
export type TargetId = Brand<string, "TargetId">;
export type CaptureId = Brand<string, "CaptureId">;
export type TakeId = Brand<string, "TakeId">;
export type EntryId = Brand<string, "EntryId">;
export type SongId = Brand<string, "SongId">;
export type NoteId = Brand<string, "NoteId">;
export type JobId = Brand<string, "JobId">;
export type ReleaseId = Brand<string, "ReleaseId">;
export type DistributionId = Brand<string, "DistributionId">;
export type ExportPlanId = Brand<string, "ExportPlanId">;
export type DeviceId = Brand<string, "DeviceId">;
export type InputLeaseId = Brand<string, "InputLeaseId">;
export type PlaybackId = Brand<string, "PlaybackId">;
export type EditingSessionId = Brand<string, "EditingSessionId">;
export type MethodPresetId = Brand<string, "MethodPresetId">;
export type SubbankId = Brand<string, "SubbankId">;
export type DiagnosticsId = Brand<string, "DiagnosticsId">;

export type ByteCount = Brand<number, "ByteCount">;
export type SampleCount = Brand<number, "SampleCount">;
export type SamplePosition = Brand<number, "SamplePosition">;

/* 表示と入力でそのまま文字列として使うもの。 取り違える相手がいない。 */
export type DateTime = string;
export type Base64Bytes = string;
