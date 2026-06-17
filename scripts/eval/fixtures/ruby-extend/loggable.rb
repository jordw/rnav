module Loggable
  def log
    "log line"
  end
end

class Service
  extend Loggable
end
