import { Button, Empty } from "@devforge/ui";
import { CircleAlert } from "lucide-react";
import { Component, type ReactNode } from "react";

export interface PluginErrorBoundaryProps {
  /** Words the failure for the user. */
  describe: (error: unknown) => string;
  retryLabel: string;
  /** Called when the user asks to try again; the boundary resets itself too. */
  onRetry?: () => void;
  /** Told about every failure, e.g. for the plugin's crash record. */
  onError?: (error: unknown) => void;
  children: ReactNode;
}

interface State {
  error: unknown;
  failed: boolean;
}

/** Keeps a plugin's failure inside its own area: the rest of the window goes on. */
export class PluginErrorBoundary extends Component<PluginErrorBoundaryProps, State> {
  override state: State = { error: null, failed: false };

  static getDerivedStateFromError(error: unknown): State {
    return { error, failed: true };
  }

  override componentDidCatch(error: unknown): void {
    this.props.onError?.(error);
  }

  override render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <Empty
        className="flex-1"
        icon={<CircleAlert size={24} strokeWidth={1.5} />}
        title={this.props.describe(this.state.error)}
        action={
          <Button
            size="sm"
            onClick={() => {
              this.setState({ error: null, failed: false });
              this.props.onRetry?.();
            }}
          >
            {this.props.retryLabel}
          </Button>
        }
      />
    );
  }
}
