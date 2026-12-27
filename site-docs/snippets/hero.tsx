import { signal, Text, View } from "nsh";
import { Permissions, PermissionsError } from "nsh-permissions";

const permissions = new Permissions();
const camera = signal("not asked");

export function CameraScreen() {
  const ask = () => {
    permissions.request("camera").then(
      (status) => camera.set(status),
      (error: unknown) => camera.set(error instanceof PermissionsError ? error.code : "unknown error"),
    );
  };

  return (
    <View class="flex-1 gap-3 p-4">
      <Text>{camera()}</Text>
      <Text role="button" onPress={ask}>Allow camera</Text>
    </View>
  );
}
