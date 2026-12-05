import { mount, signal, Text, View } from "nsh";
import { Permissions, PermissionsError, type Permission, type Status } from "nsh-permissions";

const permissions = new Permissions();

const KINDS: Permission[] = [
  "camera",
  "microphone",
  "photos",
  "locationWhenInUse",
  "notifications",
  "bluetooth",
  "contacts",
  "calendar",
];

const selected = signal<Permission>("camera");
const result = signal("Not checked yet");

function codeOf(error: unknown): string {
  return error instanceof PermissionsError ? error.code : "unknown error";
}

function App() {
  const check = () => {
    const kind = selected();
    result.set(`Checking ${kind}`);
    permissions.check(kind).then(
      (status: Status) => result.set(`${kind}: ${status}`),
      (error: unknown) => result.set(`${kind}: ${codeOf(error)}`),
    );
  };

  const request = () => {
    const kind = selected();
    result.set(`Requesting ${kind}`);
    permissions.request(kind).then(
      (status: Status) => result.set(`${kind}: ${status}`),
      (error: unknown) => result.set(`${kind}: ${codeOf(error)}`),
    );
  };

  const settings = () => {
    const kind = selected();
    permissions.openSettings(kind).then(
      () => result.set(`Opened settings for ${kind}`),
      (error: unknown) => result.set(`${kind}: ${codeOf(error)}`),
    );
  };

  return (
    <View class="flex-1 gap-4 p-4">
      <Text testID="title" class="text-foreground">nsh-permissions demo</Text>
      <View class="flex-row flex-wrap gap-2">
        {KINDS.map((kind) => (
          <Text
            testID={`kind-${kind}`}
            role="button"
            onPress={() => {
              selected.set(kind);
              result.set(`Selected ${kind}`);
            }}
            class="rounded-(--radius) bg-muted px-3 py-1"
          >
            {kind}
          </Text>
        ))}
      </View>
      <Text testID="result" class="text-foreground">{result()}</Text>
      <View class="flex-row gap-2">
        <Text testID="check" role="button" onPress={check} class="rounded-(--radius) bg-muted px-3 py-2">
          Check
        </Text>
        <Text testID="request" role="button" onPress={request} class="rounded-(--radius) bg-muted px-3 py-2">
          Request
        </Text>
        <Text testID="settings" role="button" onPress={settings} class="rounded-(--radius) bg-muted px-3 py-2">
          Open Settings
        </Text>
      </View>
    </View>
  );
}

mount(App);
